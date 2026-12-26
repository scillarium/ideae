//! An agent at work in the task's Web tabs (`browser_*` of ideae's MCP
//! server). In the task's own Chrome (its stands, public pages) it works
//! freely, seen by the user, with Stop. In the user's browser, where their
//! logins are, it is let in by them: a job, with a goal, for one tab, on
//! the hosts they allowed, to look or to act; asked over its agent's tab
//! (`over_tab::TabAsk`), as each press that may save something is, with
//! what it changed read from the page itself (`browser/hand.rs`).
//!
//! The user may be away: a question outlives the call that asked it
//! ([`Reply`]): the call is answered in time for its client, and the
//! user's word, with what came of it, goes to the agent as a message.
//! Signing in is the user's: the agent does not see such a page and is told
//! when it is over. What was done is kept for them (`visits.rs`).

use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::cell::RefCell;
use std::time::Instant;

use base64::Engine as _;
use serde_json::Value;

use super::over_tab::{TabAsk, bar};
use super::*;
use crate::browser::hand::{self, Asked, Commit, Do, End, Limits, Page, Ran, Saved};
use crate::browser::{AgentAt, AgentWord, BrowserView, UserBrowser, host_of};
use crate::mcp::Answer;

/// A call is answered within this, the user's word come or not: clients give one about a minute.
const PATIENCE: Duration = Duration::from_secs(25);
/// Unused so long, the user's browser is closed to the agent again.
const IDLE: Duration = Duration::from_secs(30 * 60);
const LOAD: Duration = Duration::from_secs(20);

fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Who changes things at a site in one of the user's browsers: one job at a
/// time, or two tasks' forms would be saved over one another.
static HOLDS: Mutex<Vec<Hold>> = Mutex::new(Vec::new());

struct Hold {
    browser: UserBrowser,
    host: String,
    job: u64,
    /// The agent: one may have two tabs of a site.
    by: (PathBuf, Who),
    task: String,
}

fn hold(browser: &UserBrowser, hosts: &[String], job: u64, by: (PathBuf, Who), task: &str) -> Result<(), String> {
    let mut holds = HOLDS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(other) = holds.iter().find(|h| h.browser == *browser && h.by != by && hosts.contains(&h.host)) {
        return Err(format!("The agent of the task {:?} is changing things at {} now: look, but change nothing until it is done. Try again later.", other.task, other.host));
    }
    for host in hosts {
        if !holds.iter().any(|h| h.browser == *browser && h.host == *host && h.job == job) {
            holds.push(Hold { browser: browser.clone(), host: host.clone(), job, by: by.clone(), task: task.to_string() });
        }
    }
    Ok(())
}

fn let_go(job: u64) {
    HOLDS.lock().unwrap_or_else(|e| e.into_inner()).retain(|h| h.job != job);
}

/// Where an answer goes: to the call that waits for it, or, once that was
/// told the user is away, to the agent as a message.
#[derive(Clone)]
struct Reply {
    who: Who,
    call: Rc<RefCell<Option<async_channel::Sender<Answer>>>>,
    /// What was done already and not told yet: put before the answer, whenever it comes.
    done: Rc<RefCell<String>>,
}

impl Reply {
    /// The agent gave the call up itself (Esc, its end), before it was told to wait.
    fn given_up(&self) -> bool {
        self.call.borrow().as_ref().is_some_and(|call| call.is_closed())
    }
}

/// The user's browser open to an agent.
struct Job {
    id: u64,
    who: Who,
    /// The tab it is for.
    tab: usize,
    browser: UserBrowser,
    limits: Limits,
    used: Instant,
    book: visits::Book,
    /// What the page waits for the user to do before the agent sees it again.
    away: Option<Away>,
}

struct Away {
    at: AgentAt,
    /// The page's address then: "not a sign-in" is of it.
    url: String,
    reply: Reply,
}

/// A question to the user, over the agent's tab.
struct WebAsk {
    id: u64,
    reply: Reply,
    what: Question,
}

enum Question {
    /// To be let into the user's browser, or for more there.
    Open { url: String, tab: Option<usize>, hosts: Vec<String>, act: bool, goal: String, new_page: bool },
    /// To press what may save something.
    Press { job: u64, commit: Box<Commit>, picture: Option<(Arc<Image>, Vec<u8>)>, rest: Rest },
}

/// Steps a run stopped at, to go on with once the user says so.
#[derive(Clone)]
struct Rest {
    steps: Vec<Do>,
    at: usize,
    told: Vec<String>,
    picture: bool,
    done: bool,
}

/// A call at work in a tab.
struct Run {
    id: u64,
    tab: usize,
    who: Who,
    stop: Arc<AtomicBool>,
}

#[derive(Default)]
pub(super) struct WebAgents {
    jobs: Vec<Job>,
    asks: Vec<WebAsk>,
    runs: Vec<Run>,
    /// The tab each agent used last.
    last: HashMap<Who, usize>,
    /// Tabs pages opened while an agent worked: told with its next answer.
    opened: Vec<usize>,
    watching: bool,
}

enum Work {
    /// To an address, or what the tab opens already.
    Open(Option<String>),
    /// `resized`: at another size or in other colors than a moment ago.
    Look { asked: Asked, picture: bool, resized: bool },
    Act { rest: Rest, allowed: Option<Commit> },
    Problems,
}

/// What came of a run, from its thread.
struct Outcome {
    /// Those of a job, and which.
    limits: Option<(u64, Limits)>,
    ran: Option<Ran>,
    saved: Vec<Saved>,
    text: Result<String, End>,
    picture: Option<Vec<u8>>,
    held: Option<Vec<u8>>,
    url: String,
}

fn word<'a>(args: &'a Value, name: &str) -> Option<&'a str> {
    args[name].as_str().map(str::trim).filter(|t| !t.is_empty())
}

fn numbered(told: &[String]) -> String {
    told.iter().enumerate().map(|(ix, line)| format!("{}. {line}\n", ix + 1)).collect()
}

/// An exact host an agent asks for: no pattern, no address of a page.
fn exact_host(text: &str) -> Option<String> {
    let host = if text.contains("://") { host_of(text)? } else { host_of(&format!("https://{text}"))? };
    let fits = host.contains('.') && !host.starts_with('.') && !host.ends_with('.') && host.chars().all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_'));
    fits.then_some(host)
}

impl TaskView {
    /// A call of an agent's to one of the browser tools.
    pub fn web_call(&mut self, tool: &str, args: &Value, who: Who, answer: async_channel::Sender<Answer>, window: &mut Window, cx: &mut Context<Self>) {
        let reply = Reply { who, call: Rc::new(RefCell::new(Some(answer))), done: Default::default() };
        let done = match tool {
            _ if self.web_allowed().is_err() => self.web_allowed(),
            "browser_open" => self.web_open(args, &reply, window, cx),
            "browser_look" => self.web_look(args, &reply, window, cx),
            "browser_act" => self.web_act(args, &reply, window, cx),
            _ => self.web_tab(args, who, cx).and_then(|tab| self.web_run(tab, Work::Problems, &reply, window, cx)),
        };
        if let Err(why) = done {
            self.web_tell(&reply, Answer::error(why), window, cx);
        }
    }

    /// Whether an agent waits for the user's word on its work in a page, or for them to sign in there.
    pub fn asks_web(&self) -> bool {
        !self.web.asks.is_empty() || self.web.jobs.iter().any(|job| job.away.is_some())
    }

    /// An agent works in a page, was let into one, or waits for a word about it: neither it nor the page goes to sleep.
    pub fn web_busy(&self) -> bool {
        !self.web.runs.is_empty() || !self.web.asks.is_empty() || !self.web.jobs.is_empty()
    }

    fn web_view(&self, tab: usize) -> Option<Entity<BrowserView>> {
        self.tabs.iter().find(|t| t.id == tab).and_then(|t| match &t.kind {
            TabKind::Browser(view) => Some(view.clone()),
            _ => None,
        })
    }

    /// The tab a call is about: the one named, the one the agent used last, or the only one it may use.
    fn web_tab(&self, args: &Value, who: Who, cx: &App) -> Result<usize, String> {
        let named = args["tab"].as_u64().or_else(|| args["tab"].as_str().and_then(|t| t.trim().parse().ok())).map(|n| n as usize);
        let mine = |tab: usize| self.web_view(tab).is_some_and(|v| !v.read(cx).is_user()) || self.web.jobs.iter().any(|j| j.tab == tab && j.who == who);
        if let Some(tab) = named {
            return match self.web_view(tab) {
                None => Err(format!("There is no Web tab {tab}. {}", self.web_list(who, cx))),
                Some(_) if !mine(tab) => Err(format!("Tab {tab} is of the user's own browser, and not open to you: browser_open with tab: {tab} and a goal asks them.")),
                Some(_) => Ok(tab),
            };
        }
        if let Some(tab) = self.web.last.get(&who).copied().filter(|tab| mine(*tab)) {
            return Ok(tab);
        }
        let all: Vec<usize> = self.tabs.iter().map(|t| t.id).filter(|tab| mine(*tab)).collect();
        match all.as_slice() {
            [one] => Ok(*one),
            [] => Err(format!("No Web tab is open to you: browser_open opens a page. {}", self.web_list(who, cx))),
            _ => Err(format!("Which tab? {}", self.web_list(who, cx))),
        }
    }

    /// The Web tabs as an agent is told of them: of the user's own only how many there are.
    fn web_list(&self, who: Who, cx: &App) -> String {
        let (mut out, mut closed) = (String::new(), 0);
        for tab in &self.tabs {
            let TabKind::Browser(view) = &tab.kind else { continue };
            let view = view.read(cx);
            let job = self.web.jobs.iter().find(|j| j.tab == tab.id && j.who == who);
            if view.is_user() && job.is_none() {
                closed += 1;
                continue;
            }
            // Where the page is away at a sign-in, its title and address are not the agent's to see.
            let shown = match job {
                Some(job) if job.away.is_some() => "waits for the user".to_string(),
                Some(job) if !job.limits.allows(&view.url()) => "at a site you were not let into".to_string(),
                _ => format!("{:?} at {}", ideae_core::text::ellipsized(&view.title(), 80), crate::browser::without_secrets(&view.url())),
            };
            let access = job.map_or("", |j| if j.limits.acts.is_empty() { ", the user's browser: you may look" } else { ", the user's browser: you may act" });
            out.push_str(&format!("- tab {}: {shown}{access}\n", tab.id));
        }
        let more = if closed > 0 { format!("{closed} more of the user's own browser, not open to you.") } else { String::new() };
        if out.is_empty() { format!("No Web tabs are open to you. {more}") } else { format!("Web tabs:\n{out}{more}") }
    }

    // -------------------------------------------------------------- calls

    fn web_allowed(&self) -> Result<(), String> {
        if !crate::state::with_settings(|s| s.web_agents) {
            return Err("The user has turned off agents' work in Web tabs (ideae: Settings → Browser).".into());
        }
        if crate::hosts::is_remote(&self.root) && !crate::layers::of_root(&self.root).values.remote_browser {
            return Err("This task is on another machine, and the user does not let agents there work in the browser here (ideae: Settings → Browser → Agents on other machines drive Chrome here).".into());
        }
        Ok(())
    }

    fn web_open(&mut self, args: &Value, reply: &Reply, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let who = reply.who;
        let tab = args["tab"].as_u64().map(|t| t as usize);
        let view = match tab {
            Some(tab) => Some(self.web_view(tab).ok_or_else(|| format!("There is no Web tab {tab}. {}", self.web_list(who, cx)))?),
            None => None,
        };
        let (act, goal) = (args["act"] == true, word(args, "goal").unwrap_or_default().to_string());
        let mut hosts = Vec::new();
        for host in args["hosts"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            hosts.push(exact_host(host).ok_or_else(|| format!("{host:?} is no exact host (console.example.com)"))?);
        }
        let Some(url) = word(args, "url") else {
            // More of a tab there is.
            let (Some(tab), Some(view)) = (tab, view) else { return Err("Give a url to open.".into()) };
            if !view.read(cx).is_user() {
                return self.web_run(tab, Work::Look { asked: Asked::default(), picture: false, resized: false }, reply, window, cx);
            }
            let url = view.read(cx).url();
            let host = host_of(&url).filter(|h| !h.is_empty()).ok_or("That tab shows no site yet: give a url.")?;
            hosts.insert(0, host);
            return self.ask_open(url, Some(tab), hosts, act, goal, false, reply, window, cx);
        };
        let url = hand::address(url)?;
        if url.starts_with("file:") && crate::hosts::is_remote(&self.root) {
            return Err("Files of another machine are not opened in a tab here.".into());
        }
        let public = args["logins"] == false;
        let is_user = view.as_ref().map(|v| v.read(cx).is_user());
        // A stand is told by its name's address, which may take a moment.
        let (root, asked) = (self.root.clone(), url.clone());
        let reply = reply.clone();
        cx.spawn_in(window, async move |this, cx| {
            let stand = public || !asked.starts_with("http") || cx.background_spawn(crate::procs::on_thread(move || crate::browser::is_stand(&root, &asked))).await;
            let _ = this.update_in(cx, |t, window, cx| {
                if reply.given_up() {
                    return;
                }
                let done = if stand {
                    match (tab, is_user) {
                        (_, Some(true)) => Err("That tab is of the user's own browser: this page opens in the task's, leave tab out.".into()),
                        (tab, _) => {
                            t.web_go(tab, url, reply.clone(), window, cx);
                            Ok(())
                        }
                    }
                } else if is_user == Some(false) {
                    Err("That tab is of the task's own browser, with no logins: leave tab out to ask for the user's, or say logins: false for a public page.".into())
                } else {
                    match host_of(&url) {
                        Some(host) => {
                            hosts.insert(0, host);
                            t.ask_open(url, tab, hosts, act, goal, true, &reply, window, cx)
                        }
                        None => Err("That is no address of a site.".into()),
                    }
                };
                if let Err(why) = done {
                    t.web_tell(&reply, Answer::error(why), window, cx);
                }
            });
        })
        .detach();
        Ok(())
    }

    /// A page of the task's own browser: gone to in its tab, or opened in one of its own, behind what the user looks at.
    fn web_go(&mut self, tab: Option<usize>, url: String, reply: Reply, window: &mut Window, cx: &mut Context<Self>) {
        let then = reply.clone();
        let go = move |t: &mut Self, url: String, window: &mut Window, cx: &mut Context<Self>| {
            let (tab, work) = match tab {
                Some(tab) => (tab, Work::Open(Some(url))),
                None => (t.web_new_tab(url, None, window, cx), Work::Open(None)),
            };
            if let Err(why) = t.web_run(tab, work, &reply, window, cx) {
                t.web_tell(&reply, Answer::error(why), window, cx);
            }
        };
        if crate::hosts::is_remote(&self.root) && crate::browser::is_local(&url) {
            let (root, asked) = (self.root.clone(), url);
            cx.spawn_in(window, async move |this, cx| {
                let reached = cx.background_spawn(crate::procs::on_thread(move || crate::hostfs::reach(&root, &asked))).await;
                let _ = this.update_in(cx, |t, window, cx| match reached {
                    Ok(url) => go(t, url, window, cx),
                    Err(e) => t.web_tell(&then, Answer::error(format!("The page's port there was not reached through ssh: {e}")), window, cx),
                });
            })
            .detach();
        } else {
            go(self, url, window, cx);
        }
    }

    fn web_new_tab(&mut self, url: String, user: Option<crate::browser::UserMark>, window: &mut Window, cx: &mut Context<Self>) -> usize {
        self.add_page(crate::browser::Source::Url(url), false, user, window, cx);
        self.tabs.last().map_or(0, |t| t.id)
    }

    /// Let in already, for as much: gone to at once; else the user is asked.
    #[allow(clippy::too_many_arguments)]
    fn ask_open(&mut self, url: String, tab: Option<usize>, mut hosts: Vec<String>, act: bool, goal: String, new_page: bool, reply: &Reply, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let who = reply.who;
        if !crate::state::with_settings(|s| s.web_agents_logins) {
            return Err("The user keeps their own browser closed to agents (ideae: Settings → Browser). For a public page, say logins: false.".into());
        }
        if !crate::browser::user_browser_here() {
            return Err("The user's own browser cannot run here: no Chrome was found. For a public page, say logins: false.".into());
        }
        if crate::workspace::present::on() {
            return Err("The user is presenting now: their own browser stays closed until they are done. Go on with something else.".into());
        }
        hosts.dedup();
        let job = self.web.jobs.iter().find(|j| j.who == who && tab.is_none_or(|tab| tab == j.tab) && hosts.iter().all(|h| j.limits.hosts.contains(h) && (!act || j.limits.may_act(h))));
        if let Some(job) = job {
            let tab = job.tab;
            return self.web_run(tab, Work::Open(new_page.then_some(url)), reply, window, cx);
        }
        if tab.is_some_and(|tab| self.web.jobs.iter().any(|j| j.tab == tab && j.who != who)) {
            return Err("Another agent of this task works in that tab.".into());
        }
        if goal.is_empty() {
            return Err("Say in goal what you are to do there: the user is asked to let you in, and sees it.".into());
        }
        if self.web.asks.iter().any(|a| a.reply.who == who && matches!(a.what, Question::Open { .. })) {
            return Err("You ask the user to let you into their browser already: wait for their answer.".into());
        }
        let goal = ideae_core::text::ellipsized(&goal, 600).into_owned();
        self.web_ask(reply.clone(), Question::Open { url, tab, hosts, act, goal, new_page }, "Its agent asks to work in your browser", window, cx);
        Ok(())
    }

    fn web_look(&mut self, args: &Value, reply: &Reply, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        if args["tabs"] == true {
            let list = self.web_list(reply.who, cx);
            self.web_tell(reply, Answer::ok(list), window, cx);
            return Ok(());
        }
        let tab = self.web_tab(args, reply.who, cx)?;
        let (size, colors) = (word(args, "size"), word(args, "colors"));
        let resized = size.is_some() || colors.is_some();
        if let Some(view) = self.web_view(tab).filter(|_| resized) {
            self.web_closed(tab, reply.who, cx)?;
            view.update(cx, |v, cx| v.look_as(size, colors, cx))?;
        }
        let within = match &args["within"] {
            Value::Null => 0,
            given => hand::number_of(given).ok_or("within is an element's number, e12")?,
        };
        let asked = Asked { within, find: word(args, "find").map(str::to_string), whole: args["whole"] == true, from: args["from"].as_u64().unwrap_or(0) as usize };
        self.web_run(tab, Work::Look { asked, picture: args["picture"] == true, resized }, reply, window, cx)
    }

    fn web_act(&mut self, args: &Value, reply: &Reply, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let tab = self.web_tab(args, reply.who, cx)?;
        let done = args["done"] == true;
        if args["steps"].as_array().is_none_or(|s| s.is_empty()) && done {
            self.web_done(tab, reply.who, cx);
            self.web_tell(reply, Answer::ok("Done: the tab is the user's again."), window, cx);
            return Ok(());
        }
        let steps = hand::steps_of(args)?;
        let rest = Rest { steps, at: 0, told: Vec::new(), picture: args["picture"] == true, done };
        self.web_run(tab, Work::Act { rest, allowed: None }, reply, window, cx)
    }

    // --------------------------------------------------------------- runs

    /// Why no call works in the tab now, if none does.
    fn web_closed(&self, tab: usize, who: Who, cx: &App) -> Result<(), String> {
        if self.web.runs.iter().any(|r| r.tab == tab) {
            return Err("Another call works in this tab now: one at a time.".into());
        }
        if !self.web_view(tab).is_some_and(|v| v.read(cx).is_user()) {
            return Ok(());
        }
        if !crate::state::with_settings(|s| s.web_agents_logins) {
            return Err("The user keeps their own browser closed to agents now (ideae: Settings → Browser).".into());
        }
        if crate::workspace::present::on() {
            return Err("The user is presenting now: their own browser stays closed until they are done. Go on with something else.".into());
        }
        let job = self.web.jobs.iter().find(|j| j.tab == tab && j.who == who);
        let asks = self.web.asks.iter().any(|a| {
            a.reply.who == who
                && match &a.what {
                    Question::Press { job: of, .. } => job.is_some_and(|j| j.id == *of),
                    Question::Open { tab: of, .. } => *of == Some(tab),
                }
        });
        if asks {
            return Err("This tab waits for the user's answer to what you asked last: you are told once they gave it.".into());
        }
        match job.and_then(|j| j.away.as_ref()).map(|away| &away.at) {
            Some(AgentAt::Off(host)) => Err(format!("The page is at {host}, which you may not see: you are told once it is back, or the user allows it.")),
            Some(_) => Err("The page asks the user to sign in, which is theirs to do: you are told once they have.".into()),
            None => Ok(()),
        }
    }

    fn web_run(&mut self, tab: usize, work: Work, reply: &Reply, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let who = reply.who;
        let Some(view) = self.web_view(tab) else { return Err("The tab was closed.".into()) };
        self.web_closed(tab, who, cx)?;
        let is_user = view.read(cx).is_user();
        let mut limits = None;
        let mut job_id = 0;
        if is_user {
            let task = self.list_title.borrow().to_string();
            let Some(job) = self.web.jobs.iter_mut().find(|j| j.tab == tab && j.who == who) else { return Err("This tab is not open to you: ask with browser_open.".into()) };
            job.used = Instant::now();
            if let Work::Act { rest, .. } = &work {
                let changes = rest.steps.iter().any(|s| !matches!(s, Do::Scroll { .. } | Do::Hover(_) | Do::Wait { .. } | Do::Go(_) | Do::Back | Do::Reload));
                if !job.limits.acts.is_empty() && changes {
                    hold(&job.browser, &job.limits.acts, job.id, (self.root.clone(), who), &task)?;
                }
            }
            limits = Some(job.limits.clone());
            job_id = job.id;
        }
        self.web.last.insert(who, tab);
        let stop: Arc<AtomicBool> = Default::default();
        let id = next_id();
        self.web.runs.push(Run { id, tab, who, stop: stop.clone() });
        let page = view.update(cx, |v, cx| v.for_agent(stop.clone(), window, cx));
        self.web_show(cx);
        let files = (!crate::hosts::is_remote(&self.root)).then(|| self.root.clone());
        let reply = reply.clone();
        cx.spawn_in(window, async move |this, cx| {
            let (tx, rx) = async_channel::bounded(1);
            std::thread::spawn(move || {
                let _ = tx.send_blocking(work_in(&page, work, limits.map(|l| (job_id, l)), files.as_deref()));
            });
            // The agent gave its call up: what it asked for ends too.
            let outcome = loop {
                let tick = cx.background_executor().timer(Duration::from_millis(300));
                match futures::future::select(std::pin::pin!(rx.recv()), std::pin::pin!(tick)).await {
                    futures::future::Either::Left((outcome, _)) => break outcome.ok(),
                    futures::future::Either::Right(_) if reply.given_up() => stop.store(true, Ordering::SeqCst),
                    futures::future::Either::Right(_) => {}
                }
            };
            let _ = this.update_in(cx, |t, window, cx| {
                t.web.runs.retain(|r| r.id != id);
                if let Some((outcome, rest, done)) = outcome {
                    t.web_came(tab, outcome, rest, done, reply, window, cx);
                } else {
                    t.web_tell(&reply, Answer::error("The work in the page broke off."), window, cx);
                }
                t.web_show(cx);
            });
        })
        .detach();
        Ok(())
    }

    /// What came of a run: kept, told to the agent, or put to the user.
    #[allow(clippy::too_many_arguments)]
    fn web_came(&mut self, tab: usize, outcome: Outcome, rest: Option<Rest>, looked: bool, reply: Reply, window: &mut Window, cx: &mut Context<Self>) {
        let Outcome { limits, ran, saved, text, picture, held, url } = outcome;
        let who = reply.who;
        let is_user = limits.is_some();
        let job = self.web.jobs.iter_mut().find(|j| limits.as_ref().is_some_and(|(id, _)| *id == j.id));
        if is_user && job.is_none() {
            // Stopped, or the tab closed, meanwhile.
            return self.web_tell(&reply, Answer::error("The user ended your work in this tab. Ask them before you go on there."), window, cx);
        }
        let (mut told, mut at, mut count) = (Vec::new(), 0, 0);
        if let Some(rest) = &rest {
            (told, at, count) = (rest.told.clone(), rest.at, rest.steps.len());
        }
        if let Some(job) = job {
            job.used = Instant::now();
            // The rest of them is the user's, who may have allowed more meanwhile.
            if let Some((_, limits)) = limits {
                (job.limits.dirty, job.limits.touched) = (limits.dirty, limits.touched);
            }
            let mut saved = saved.into_iter();
            if let Some(ran) = &ran {
                // The press allowed is the first of its run.
                let mut lines = ran.told.iter();
                if let (Some(line), Some(s)) = (lines.next(), saved.next()) {
                    let sent = if s.sent.is_empty() { "nothing seen sent".into() } else { format!("sent {}", s.sent.join(", ")) };
                    job.book.note(format!("{line} ({sent})"), true, s.after.into_iter().collect(), cx);
                    told.push(format!("{line}, as the user allowed ({sent})"));
                } else if let Some(line) = ran.told.first() {
                    job.book.note(line.clone(), false, Vec::new(), cx);
                    told.push(line.clone());
                }
                for line in lines {
                    job.book.note(line.clone(), false, Vec::new(), cx);
                    told.push(line.clone());
                }
            } else if looked && text.is_ok() {
                job.book.note(format!("looked at {}", crate::browser::without_secrets(&url)), false, Vec::new(), cx);
            }
        } else if let Some(ran) = &ran {
            told.extend(ran.told.iter().cloned());
        }
        let done = numbered(&told);
        let left = |from: usize| match count.saturating_sub(from) {
            0 => String::new(),
            1 => format!("Step {} was not done.\n", from + 1),
            _ => format!("Steps {} to {count} were not done.\n", from + 1),
        };
        let opened = self.web_opened(cx);
        // The page away from the agent, before or after its steps: the same to it.
        let end = match (ran, text) {
            (Some(ran), text) => {
                at = ran.at;
                match (ran.end, text) {
                    (End::Done | End::Failed(_) | End::Long, Err(e @ (End::Off(_) | End::SignIn))) if ran.at >= count && rest.as_ref().is_some_and(|r| r.done) => Err((End::Done, format!("The page is now {}, which is not shown to you.", if e == End::SignIn { "one to sign in at" } else { "at another site" }))),
                    (End::Done | End::Failed(_) | End::Long, Err(e @ (End::Off(_) | End::SignIn | End::Stopped))) => Err((e, String::new())),
                    (end, text) => Err((end, text.unwrap_or_else(|e| why_told(&e)))),
                }
            }
            (None, Ok(text)) => Ok(text),
            (None, Err(e)) => Err((e, String::new())),
        };
        let picture = picture.map(|p| base64::engine::general_purpose::STANDARD.encode(p));
        let answer = |text: String, error: bool| Answer { text, error, picture };
        match end {
            Ok(text) => {
                let head = if is_user { format!("Tab {tab}, the user's browser. ") } else { format!("Tab {tab}. ") };
                self.web_tell(&reply, answer(format!("{opened}{head}{text}"), false), window, cx);
            }
            Err((End::Done, after)) => {
                let over = rest.as_ref().is_some_and(|r| r.done);
                if over {
                    self.web_done(tab, who, cx);
                }
                let note = if over && is_user { "\nThe tab is the user's again." } else { "" };
                self.web_tell(&reply, answer(format!("{done}{opened}{after}{note}"), false), window, cx);
            }
            Err((End::Failed(why), after)) if ran_none(&rest) => self.web_tell(&reply, answer(format!("{why}\n{after}"), true), window, cx),
            Err((End::Failed(why), after)) => {
                self.web_tell(&reply, answer(format!("{done}Step {} did not go: {why}\n{}{opened}\n{after}", at + 1, left(at + 1)), true), window, cx)
            }
            Err((End::Long, after)) => self.web_tell(&reply, answer(format!("{done}This took long. {}Go on with them in another call.\n{opened}{after}", left(at)), false), window, cx),
            Err((End::Yields, _)) => {
                self.web_tell(&reply, answer(format!("{done}The user works in this tab themselves now. {}Look again in a while.", left(at)), true), window, cx)
            }
            Err((End::Stopped, _)) => {
                self.web_tell(&reply, answer(format!("{done}The user stopped your work in this tab. {}Ask them before you go on there.", left(at)), true), window, cx)
            }
            Err((End::Held(commit), _)) => {
                let Some(job) = self.web.jobs.iter().find(|j| j.tab == tab && j.who == who).map(|j| j.id) else { return };
                let Some(rest) = rest else { return };
                let picture = held.map(|bytes| (Arc::new(Image::from_bytes(ImageFormat::Jpeg, bytes.clone())), bytes));
                self.web_ask(reply, Question::Press { job, commit, picture, rest: Rest { at, told, ..rest } }, "Its agent asks before it presses", window, cx);
            }
            Err((end @ (End::Off(_) | End::SignIn), _)) => {
                let at_ = if let End::Off(host) = end { AgentAt::Off(host) } else { AgentAt::SignIn };
                let told = match &at_ {
                    AgentAt::Off(host) => format!("The agent's page went to {host}, which it does not see. Sign in there, or let it look, and it goes on."),
                    _ => "A page the agent works in asks you to sign in. It goes on once you have.".into(),
                };
                if let Some(job) = self.web.jobs.iter_mut().find(|j| j.tab == tab && j.who == who) {
                    job.book.note(match &at_ { AgentAt::Off(host) => format!("the page went to {host}, not shown to the agent"), _ => "the page asked to sign in, not shown to the agent".into() }, false, Vec::new(), cx);
                    job.away = Some(Away { at: at_, url, reply: reply.clone() });
                }
                self.web_wait_away(tab, who, window, cx);
                *reply.done.borrow_mut() = format!("{done}{}", left(at));
                self.web_patience(&reply, format!("The page now waits for the user: it asks to sign in, or went to a site you were not let into. They were told. You get a message once it is back; until then, do something else or end your turn, and do not call again for this tab."), window, cx);
                self.web_waits("Its agent's page waits for you", told, cx);
            }
        }
    }

    /// Pages opened by those an agent works in, told once.
    fn web_opened(&mut self, cx: &App) -> String {
        let opened = std::mem::take(&mut self.web.opened);
        let mut out = String::new();
        for tab in opened {
            match self.web_view(tab).map(|v| v.read(cx).is_user()) {
                Some(false) => out.push_str(&format!("The page opened tab {tab}: browser_look tab: {tab} tells it.\n")),
                Some(true) => out.push_str(&format!("The page opened a tab of the user's own browser, not open to you: browser_open with tab: {tab} and a goal asks for it, if you need it.\n")),
                None => {}
            }
        }
        out
    }

    /// A page an agent's page opened: noted for its next answer.
    pub(super) fn web_popup(&mut self, tab: usize) {
        self.web.opened.push(tab);
    }

    /// Whether an agent works in that page right now: what it opens stays behind what the user looks at.
    pub(super) fn web_acts_in(&self, page: &str, cx: &App) -> bool {
        self.web.runs.iter().filter_map(|r| self.web_view(r.tab)).any(|v| v.read(cx).agent_acts_in(page))
    }

    /// Whether an agent has work in a page that is to reach it yet: not put to sleep.
    pub(super) fn web_waits_for(&self, who: Who) -> bool {
        let web = &self.web;
        web.runs.iter().any(|r| r.who == who) || web.asks.iter().any(|a| a.reply.who == who) || web.jobs.iter().any(|j| j.who == who)
    }

    // ------------------------------------------------------------ answers

    /// To the call that waits, or to the agent as a message.
    fn web_tell(&mut self, reply: &Reply, mut answer: Answer, window: &mut Window, cx: &mut Context<Self>) {
        answer.text.insert_str(0, &std::mem::take(&mut *reply.done.borrow_mut()));
        let call = reply.call.borrow_mut().take();
        if let Some(call) = call {
            let _ = call.try_send(answer);
            return;
        }
        let mut text = format!("[ideae, of your browser work] {}", answer.text.trim());
        if answer.picture.is_some() {
            text.push_str("\n(browser_look with picture: true shows how it looks.)");
        }
        self.web_message(reply.who, text, window, cx);
    }

    fn web_message(&mut self, who: Who, text: String, window: &mut Window, cx: &mut Context<Self>) {
        use crate::agent::AgentStatus::*;
        let told = match who {
            Who::Main => self.message_agent(text, window, cx) != Told::Not,
            Who::Question(_) => match self.agent_of_mut(who) {
                Some(agent) if matches!(agent.status, Working | NeedsInput(_)) => {
                    agent.wait_for_turn(text);
                    true
                }
                Some(agent) if matches!(agent.status, Idle | Done) => {
                    self.submit_to(who, text, window, cx);
                    true
                }
                _ => false,
            },
        };
        if !told {
            window.push_notification(Notification::warning("Its agent is not running: it was not told what came of its work in the browser.").title("Not told to the agent"), cx);
        }
    }

    /// The call waits for the user no longer than its client does: then it is told `waiting`, and the answer comes as
    /// a message. Given up by the agent before that, what it asked is taken back.
    fn web_patience(&mut self, reply: &Reply, waiting: String, window: &mut Window, cx: &mut Context<Self>) {
        let reply = reply.clone();
        if reply.call.borrow().is_none() {
            // Told to wait once already: that it waits for another thing now is news.
            if !reply.done.borrow().is_empty() {
                self.web_tell(&reply, Answer::ok(waiting), window, cx);
            }
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            const LOOK: Duration = Duration::from_millis(300);
            let mut waited = Duration::ZERO;
            loop {
                cx.background_executor().timer(LOOK).await;
                waited += LOOK;
                if reply.call.borrow().is_none() {
                    return;
                }
                if reply.given_up() {
                    let _ = this.update_in(cx, |t, window, cx| t.web_given_up(&reply, window, cx));
                    return;
                }
                if waited > PATIENCE {
                    if let Some(call) = reply.call.borrow_mut().take() {
                        let done = std::mem::take(&mut *reply.done.borrow_mut());
                        let _ = call.try_send(Answer::ok(format!("{done}{waiting}")));
                    }
                    return;
                }
            }
        })
        .detach();
    }

    fn web_given_up(&mut self, reply: &Reply, _: &mut Window, cx: &mut Context<Self>) {
        let same = |other: &Reply| Rc::ptr_eq(&other.call, &reply.call);
        let gone: Vec<u64> = self.web.asks.iter().filter(|a| same(&a.reply)).map(|a| a.id).collect();
        for id in gone {
            self.web_take_ask(id, cx);
        }
        // A page that waits for the user is told of when it is back all the same: as a message.
        reply.call.borrow_mut().take();
        self.web_show(cx);
    }

    // ---------------------------------------------------------- questions

    fn web_waits(&mut self, title: &'static str, told: String, cx: &mut Context<Self>) {
        cx.emit(TaskEvent::WebWaits(title, told));
        cx.emit(TaskEvent::Changed);
        cx.notify();
    }

    fn web_ask(&mut self, reply: Reply, what: Question, title: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let id = next_id();
        let told = match &what {
            Question::Open { hosts, goal, .. } => format!("{}: {goal}", hosts.first().cloned().unwrap_or_default()),
            Question::Press { commit, .. } => format!("{} at {}", commit.what, host_of(&commit.url).unwrap_or_default()),
        };
        let waiting = "The user has not answered yet; the question waits for them. You get a message with their answer and what came of it: until then, do something else or end your turn, and do not call again for this.".to_string();
        self.web.asks.push(WebAsk { id, reply: reply.clone(), what });
        self.put_tab_ask(TabAsk { key: format!("web-{id}").into(), who: reply.who, draw: Rc::new(move |t, cx| t.render_web_ask(id, cx)) }, cx);
        self.web_show(cx);
        self.web_patience(&reply, waiting, window, cx);
        self.web_waits(title, told, cx);
    }

    /// Whether what waits is before the user; out of view, the asking agent's tab is put in front, for when they come.
    pub fn web_ask_in_sight(&mut self, in_view: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(ask) = self.web.asks.last() {
            let (key, who) = (format!("web-{}", ask.id), ask.reply.who);
            if !in_view {
                self.front_for_ask(who, window, cx);
            }
            return self.tab_ask_in_sight(&key);
        }
        self.web.jobs.iter().filter(|j| j.away.is_some()).all(|j| self.is_shown(j.tab))
    }

    fn web_take_ask(&mut self, id: u64, cx: &mut Context<Self>) -> Option<WebAsk> {
        let ix = self.web.asks.iter().position(|a| a.id == id)?;
        self.take_tab_ask(&format!("web-{id}"), cx);
        cx.emit(TaskEvent::Changed);
        cx.notify();
        let ask = self.web.asks.remove(ix);
        if let Question::Press { picture: Some((image, _)), .. } = &ask.what {
            crate::picture::release(&image.clone().into(), cx);
        }
        Some(ask)
    }

    /// The user's word on the question `id`.
    fn web_answer(&mut self, id: u64, word: Say, window: &mut Window, cx: &mut Context<Self>) {
        let Some(WebAsk { reply, what, .. }) = self.web_take_ask(id, cx) else { return };
        match what {
            Question::Open { url, tab, hosts, act, goal, new_page } => {
                let act = act && word != Say::Look;
                match word {
                    Say::No => self.web_tell(&reply, Answer::error("The user did not let you into their browser for this. Do not ask again for the same: go on without it, or ask them what they want."), window, cx),
                    Say::NoLogins => self.web_go(None, url, reply, window, cx),
                    _ => {
                        let who = reply.who;
                        let given = tab.or_else(|| self.web.jobs.iter().find(|j| j.who == who && hosts.first().is_some_and(|h| j.limits.hosts.contains(h))).map(|j| j.tab)).filter(|tab| self.web_view(*tab).is_some());
                        let made = given.is_none();
                        let tab = match given {
                            Some(tab) => tab,
                            None => self.web_new_tab(url.clone(), Some(crate::browser::user_mark(&self.root)), window, cx),
                        };
                        self.web_let_in(tab, who, hosts, act, goal, window, cx);
                        if let Err(why) = self.web_run(tab, Work::Open((new_page && !made).then_some(url)), &reply, window, cx) {
                            self.web_tell(&reply, Answer::ok(format!("The user let you in, tab {tab}. Go on there with browser_look once you can: {why}")), window, cx);
                        }
                    }
                }
            }
            Question::Press { job, commit, picture, rest } => {
                let Some(there) = self.web.jobs.iter_mut().find(|j| j.id == job) else { return };
                there.used = Instant::now();
                let tab = there.tab;
                let fields: String = commit.fields.iter().map(|f| format!("; {}: {:?} → {:?}", f.label, f.old, f.new)).collect();
                if word == Say::No {
                    there.book.note(format!("you declined: {}{fields}", commit.what), false, Vec::new(), cx);
                    let done = numbered(&rest.told);
                    self.web_tell(&reply, Answer::error(format!("{done}The user declined {}: it was not pressed, nor what comes after it. What you wrote stands in the page, not saved. Ask them what they want instead.", commit.what)), window, cx);
                } else {
                    if word == Say::Always {
                        commit.free(&mut there.limits);
                    }
                    there.book.note(format!("you allowed: {}{fields}", commit.what), true, picture.map(|(_, bytes)| bytes).into_iter().collect(), cx);
                    if let Err(why) = self.web_run(tab, Work::Act { rest, allowed: Some(*commit) }, &reply, window, cx) {
                        self.web_tell(&reply, Answer::error(why), window, cx);
                    }
                }
            }
        }
        self.web_show(cx);
    }

    /// The tab open to the agent from now on, or for more than it was.
    #[allow(clippy::too_many_arguments)]
    fn web_let_in(&mut self, tab: usize, who: Who, hosts: Vec<String>, act: bool, goal: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.web_view(tab) else { return };
        let (browser, since) = (view.read(cx).user_browser(), view.read(cx).errors_until());
        let Some(browser) = browser else { return };
        if let Some(job) = self.web.jobs.iter_mut().find(|j| j.tab == tab && j.who == who) {
            let more = hosts.clone();
            for host in hosts {
                if act && !job.limits.may_act(&host) {
                    job.limits.acts.push(host.clone());
                }
                if !job.limits.hosts.contains(&host) {
                    job.limits.hosts.push(host);
                }
            }
            job.used = Instant::now();
            (job.book.visit.hosts, job.book.visit.act) = (job.limits.hosts.clone(), !job.limits.acts.is_empty());
            job.book.note(format!("you let the agent {} at {} too", if act { "act" } else { "look" }, more.join(", ")), true, Vec::new(), cx);
        } else {
            let mut book = visits::Book::new(&self.root, hosts.clone(), goal, act);
            book.note(format!("you let the agent {} at {}", if act { "act" } else { "look" }, hosts.join(", ")), true, Vec::new(), cx);
            self.web.jobs.push(Job { id: next_id(), who, tab, browser, limits: Limits { acts: if act { hosts.clone() } else { Vec::new() }, hosts, since, ..Default::default() }, used: Instant::now(), book, away: None });
        }
        if !std::mem::replace(&mut self.web.watching, true) {
            cx.spawn_in(window, async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(30)).await;
                    let more = this.update(cx, |t, cx| {
                        // While they are asked, the time is theirs.
                        let idle: Vec<u64> = t.web.jobs.iter().filter(|j| j.used.elapsed() > IDLE && j.away.is_none() && !t.web.runs.iter().any(|r| r.tab == j.tab) && !t.web.asks.iter().any(|a| matches!(&a.what, Question::Press { job, .. } if *job == j.id))).map(|j| j.id).collect();
                        for id in idle {
                            t.web_end_job(id, "Ended: unused for half an hour.", cx);
                        }
                        t.web.watching = !t.web.jobs.is_empty();
                        t.web.watching
                    });
                    if !more.unwrap_or(false) {
                        return;
                    }
                }
            })
            .detach();
        }
        self.web_show(cx);
    }

    /// The page looked at until it is one the agent may see again.
    fn web_wait_away(&mut self, tab: usize, who: Who, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.web_view(tab) else { return };
        let Some(job) = self.web.jobs.iter().find(|j| j.tab == tab && j.who == who).map(|j| j.id) else { return };
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(1000)).await;
                let asked = this.update_in(cx, |t, window, cx| {
                    let job = t.web.jobs.iter().find(|j| j.id == job && j.away.is_some())?;
                    let limits = job.limits.clone();
                    Some((view.update(cx, |v, cx| v.for_agent(Default::default(), window, cx)), limits))
                });
                let Ok(Some((page, limits))) = asked else { return };
                let url = page.clone();
                if let Err(end) = cx.background_spawn(crate::procs::on_thread(move || page.back_in(&limits))).await {
                    // Where it waits may be another page by now: what the user is asked of is that one.
                    let at = match end {
                        End::Off(host) => AgentAt::Off(host),
                        End::SignIn => AgentAt::SignIn,
                        _ => continue,
                    };
                    let _ = this.update(cx, |t, cx| {
                        if let Some(away) = t.web.jobs.iter_mut().find(|j| j.id == job).and_then(|j| j.away.as_mut()) {
                            (away.at, away.url) = (at, url.url());
                            t.web_show(cx);
                        }
                    });
                    continue;
                }
                let _ = this.update_in(cx, |t, window, cx| {
                    let Some(away) = t.web.jobs.iter_mut().find(|j| j.id == job).and_then(|j| {
                        j.used = Instant::now();
                        j.away.take()
                    }) else {
                        return;
                    };
                    cx.emit(TaskEvent::Changed);
                    // What it was at is past: the page is told anew.
                    if t.web_run(tab, Work::Open(None), &away.reply, window, cx).is_err() {
                        t.web_tell(&away.reply, Answer::ok(format!("The page in tab {tab} is back: browser_look tells it.")), window, cx);
                    }
                });
                return;
            }
        })
        .detach();
    }

    // -------------------------------------------------------------- ends

    /// The agent said its work in the tab is finished.
    fn web_done(&mut self, tab: usize, who: Who, cx: &mut Context<Self>) {
        if let Some(id) = self.web.jobs.iter().find(|j| j.tab == tab && j.who == who).map(|j| j.id) {
            self.web_end_job(id, "The agent said it was done.", cx);
        }
    }

    /// The user's browser closed to the agent again: what waits is taken away. Who waited for it.
    fn web_end_job(&mut self, id: u64, how: &str, cx: &mut Context<Self>) -> Vec<Reply> {
        let Some(ix) = self.web.jobs.iter().position(|j| j.id == id) else { return Vec::new() };
        let mut job = self.web.jobs.remove(ix);
        job.book.end(how, cx);
        let_go(id);
        for run in self.web.runs.iter().filter(|r| r.tab == job.tab && r.who == job.who) {
            run.stop.store(true, Ordering::SeqCst);
        }
        let mut waited: Vec<Reply> = job.away.take().map(|a| a.reply).into_iter().collect();
        let asks: Vec<u64> = self.web.asks.iter().filter(|a| matches!(&a.what, Question::Press { job, .. } if *job == id)).map(|a| a.id).collect();
        for ask in asks {
            waited.extend(self.web_take_ask(ask, cx).map(|a| a.reply));
        }
        self.web_show(cx);
        cx.emit(TaskEvent::Changed);
        waited
    }

    /// The task ends, or a question's agent does: its work in the pages with it.
    pub(super) fn end_web(&mut self, who: Option<Who>, cx: &mut Context<Self>) {
        let of = |w: Who| who.is_none_or(|who| who == w);
        for run in self.web.runs.iter().filter(|r| of(r.who)) {
            run.stop.store(true, Ordering::SeqCst);
        }
        let jobs: Vec<u64> = self.web.jobs.iter().filter(|j| of(j.who)).map(|j| j.id).collect();
        let mut waited: Vec<Reply> = jobs.into_iter().flat_map(|id| self.web_end_job(id, "Ended with the task's agent.", cx)).collect();
        let asks: Vec<u64> = self.web.asks.iter().filter(|a| of(a.reply.who)).map(|a| a.id).collect();
        waited.extend(asks.into_iter().filter_map(|id| self.web_take_ask(id, cx)).map(|a| a.reply));
        for reply in waited {
            if let Some(call) = reply.call.borrow_mut().take() {
                let _ = call.try_send(Answer::error("The task was paused or closed."));
            }
        }
    }

    /// Its tab closed.
    pub(super) fn web_tab_gone(&mut self, tab: usize, window: &mut Window, cx: &mut Context<Self>) {
        for run in self.web.runs.iter().filter(|r| r.tab == tab) {
            run.stop.store(true, Ordering::SeqCst);
        }
        let jobs: Vec<u64> = self.web.jobs.iter().filter(|j| j.tab == tab).map(|j| j.id).collect();
        for id in jobs {
            for reply in self.web_end_job(id, "Its tab was closed.", cx) {
                self.web_tell(&reply, Answer::error("The user closed the tab you worked in. Ask them before you open it again."), window, cx);
            }
        }
    }

    /// The user's word on the page itself.
    pub(super) fn web_word(&mut self, view: &Entity<BrowserView>, word: AgentWord, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.iter().find(|t| matches!(&t.kind, TabKind::Browser(v) if v == view)).map(|t| t.id) else { return };
        match word {
            AgentWord::Stop => self.web_stop(tab, window, cx),
            AgentWord::Visits => self.show_visits(window, cx),
            AgentWord::AllowHost | AgentWord::NotSignIn => {
                let Some(job) = self.web.jobs.iter_mut().find(|j| j.tab == tab) else { return };
                let Some(away) = &job.away else { return };
                match (word, &away.at) {
                    (AgentWord::AllowHost, AgentAt::Off(host)) if !host.contains(' ') => {
                        job.limits.hosts.push(host.clone());
                        job.book.visit.hosts = job.limits.hosts.clone();
                        job.book.note(format!("you allowed {host} too"), true, Vec::new(), cx);
                    }
                    (AgentWord::NotSignIn, AgentAt::SignIn) => {
                        job.limits.not_signin.insert(hand::bare(&away.url).to_string());
                        job.book.note("you said the page is no sign-in".into(), true, Vec::new(), cx);
                    }
                    _ => {}
                }
                // The watch sees the page may be told now, and goes on.
            }
            AgentWord::Give(act) => {
                let url = view.read(cx).url();
                let Some(host) = host_of(&url).filter(|h| !h.is_empty() && url.starts_with("http")) else {
                    return window.push_notification(Notification::info("Open the site first: the agent is let in for the site the tab shows.").title("Not given to the agent"), cx);
                };
                if self.agent_ix(Who::Main).is_none() {
                    return window.push_notification(Notification::warning("Start the task's agent first.").title("Not given to the agent"), cx);
                }
                self.web_let_in(tab, Who::Main, vec![host.clone()], act, "Given by you from the tab".into(), window, cx);
                self.web.last.insert(Who::Main, tab);
                let may = if act { "look and act there; what saves is asked of me first" } else { "look there" };
                self.paste_to(Who::Main, format!("In the browser tab {tab} ({host}, my own login; you may {may}, with ideae's browser_look and browser_act): "), window, cx);
            }
        }
        self.web_show(cx);
    }

    /// Stop: what runs in the tab ends where it is, and the user's browser is closed to the agent.
    fn web_stop(&mut self, tab: usize, window: &mut Window, cx: &mut Context<Self>) {
        for run in self.web.runs.iter().filter(|r| r.tab == tab) {
            run.stop.store(true, Ordering::SeqCst);
        }
        let jobs: Vec<u64> = self.web.jobs.iter().filter(|j| j.tab == tab).map(|j| j.id).collect();
        for id in jobs {
            for reply in self.web_end_job(id, "You stopped it.", cx) {
                self.web_tell(&reply, Answer::error("The user stopped your work in that tab. Ask them before you go on there."), window, cx);
            }
        }
        self.web_show(cx);
    }

    // -------------------------------------------------------------- shown

    /// Each page told what of an agent's work it shows.
    fn web_show(&mut self, cx: &mut Context<Self>) {
        for tab in &self.tabs {
            let TabKind::Browser(view) = &tab.kind else { continue };
            let job = self.web.jobs.iter().find(|j| j.tab == tab.id);
            let at = if self.web.runs.iter().any(|r| r.tab == tab.id) {
                Some(AgentAt::Working)
            } else {
                job.map(|job| match &job.away {
                    Some(away) => away.at.clone(),
                    None if self.web.asks.iter().any(|a| matches!(&a.what, Question::Press { job: of, .. } if *of == job.id)) => AgentAt::Asks,
                    None => AgentAt::Allowed(!job.limits.acts.is_empty()),
                })
            };
            view.update(cx, |v, cx| v.set_agent(at, cx));
        }
        cx.notify();
    }

    /// Whether an agent is at work in the tab, for its label.
    pub(super) fn web_works_in(&self, tab: usize) -> bool {
        self.web.runs.iter().any(|r| r.tab == tab)
    }

    /// The tab beside the agent's, for the user to watch.
    fn web_beside(&mut self, tab: usize, who: Who, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.tabs.iter().position(|t| t.id == tab) else { return };
        if let Some(agent) = self.agent_ix(who).map(|ix| self.tabs[ix].pane) {
            if self.tabs[ix].pane.right == agent.right {
                self.move_to(ix, Pane { right: !agent.right, below: false }, window, cx);
            }
        }
        if let Some(ix) = self.tabs.iter().position(|t| t.id == tab) {
            self.activate(ix, window, cx);
        }
    }

    /// Over an agent's tab: the page of the user's browser it is let into, or waits for.
    pub(super) fn render_web_bar(&self, ix: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let who = self.tabs.get(ix)?.agent?;
        let job = self.web.jobs.iter().find(|j| j.who == who)?;
        let tab = job.tab;
        let hosts = job.limits.hosts.first().cloned().unwrap_or_default();
        let waits = job.away.is_some();
        let told = match &job.away {
            Some(Away { at: AgentAt::Off(host), .. }) => format!("The agent waits for you: its page went to {host}, which it does not see. Sign in there, or let it look there."),
            Some(_) => format!("The agent waits for you to sign in at {hosts}."),
            None if !job.limits.acts.is_empty() => format!("The agent works at {hosts} in your browser, with your logins; what saves is asked first."),
            None => format!("The agent may look at {hosts} in your browser, with your logins."),
        };
        let shown = self.is_shown(tab);
        Some(
            bar("web-agent", waits.then(|| crate::theme::signals(cx).asks), cx)
                .child(svg().path("side-icons/globe.svg").flex_none().size(px(12.)).text_color(cx.theme().muted_foreground))
                .child(div().flex_1().min_w_0().truncate().child(told))
                .when(!shown, |bar| bar.child(Button::new("web-show").xsmall().outline().label("Show").on_click(cx.listener(move |this, _, window, cx| this.web_beside(tab, who, window, cx)))))
                .child(Button::new("web-stop").xsmall().ghost().label("Stop").on_click(cx.listener(move |this, _, window, cx| this.web_stop(tab, window, cx))))
                .into_any_element(),
        )
    }

    /// What is asked now: "open host, host" or "press what: old → new", and the answer to it.
    #[cfg(all(test, unix))]
    pub(super) fn test_web_asks(&self) -> Vec<(u64, String)> {
        let told = |ask: &WebAsk| match &ask.what {
            Question::Open { hosts, act, .. } => format!("open {} {}", hosts.join(" "), if *act { "act" } else { "look" }),
            Question::Press { commit, picture, .. } => {
                assert!(picture.is_some());
                format!("press {}{}", commit.what, commit.fields.iter().map(|f| format!("; {}: {} → {}", f.label, f.old, f.new)).collect::<String>())
            }
        };
        self.web.asks.iter().map(|a| (a.id, told(a))).collect()
    }

    #[cfg(all(test, unix))]
    pub(super) fn test_web_answer(&mut self, word: Say, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.web.asks[0].id;
        self.web_answer(id, word, window, cx);
    }

    #[cfg(all(test, unix))]
    pub(super) fn test_web_tab(&self, who: Who) -> usize {
        self.web.last[&who]
    }

    fn render_web_ask(&self, id: u64, cx: &mut Context<Self>) -> AnyElement {
        let Some(ask) = self.web.asks.iter().find(|a| a.id == id) else { return div().into_any_element() };
        let theme = cx.theme();
        let (muted, ground, border, bad) = (theme.muted_foreground, theme.muted, theme.border, crate::theme::signals(cx).bad);
        let says = |word: Say| cx.listener(move |this: &mut Self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>| this.web_answer(id, word, window, cx));
        let title = |text: String| div().text_sm().font_weight(FontWeight::SEMIBOLD).whitespace_normal().child(text);
        let quoted = |goal: &str| {
            v_flex()
                .gap_1()
                .child(div().text_xs().text_color(muted).child("In the agent's words:"))
                .child(div().id("web-goal").max_h(px(140.)).overflow_y_scroll().p_2().rounded(px(4.)).bg(ground).text_sm().whitespace_normal().child(goal.to_string()))
        };
        match &ask.what {
            Question::Open { url, tab, hosts, act, goal, new_page } => {
                let mark = crate::browser::user_mark(&self.root);
                let whose = if mark.browser == UserBrowser::Shared { "your shared browser".to_string() } else { format!("your browser of the space {}", mark.name) };
                let more = tab.is_some_and(|tab| self.web.jobs.iter().any(|j| j.tab == tab));
                v_flex()
                    .id("web-ask")
                    .gap_2()
                    .child(title(format!("The agent asks {} {} with your logins", if more { "for more:" } else { "to work" }, if more { "to work" } else { "in your browser" })))
                    .child(
                        h_flex()
                            .gap_2()
                            .text_sm()
                            .flex_wrap()
                            .children(hosts.iter().map(|h| div().px_2().rounded(px(4.)).border_1().border_color(border).child(h.clone())))
                            .child(div().text_color(muted).child(whose)),
                    )
                    .child(quoted(goal))
                    .child(div().text_xs().text_color(muted).whitespace_normal().child(if *act {
                        "It would see these sites as you do, click and write there. Each press that may save, send or delete is asked first, with what it changed. What it sees goes to its model's servers. You see it work, and can stop it; it does not see pages where you sign in."
                    } else {
                        "It would see these sites as you do: read, scroll, follow links; not write or press buttons. What it sees goes to its model's servers. You see it work, and can stop it; it does not see pages where you sign in."
                    }))
                    .child(
                        h_flex()
                            .gap_2()
                            .justify_end()
                            .flex_wrap()
                            .child(Button::new("web-no").small().label("Decline").on_click(says(Say::No)))
                            .when(*new_page && tab.is_none(), |row| {
                                row.child(Button::new("web-no-logins").small().label("Open without my logins").tooltip(format!("{} in the task's own browser, where you are not signed in", crate::browser::without_secrets(url))).on_click(says(Say::NoLogins)))
                            })
                            .when(*act, |row| row.child(Button::new("web-look").small().label("Let it look only").on_click(says(Say::Look))))
                            .child(Button::new("web-yes").small().primary().label(if *act { "Let it work there" } else { "Let it look" }).on_click(says(Say::Yes))),
                    )
                    .into_any_element()
            }
            Question::Press { job, commit, picture, .. } => {
                let job = self.web.jobs.iter().find(|j| j.id == *job);
                let (tab, goal) = job.map_or((0, String::new()), |j| (j.tab, j.book.visit.goal.clone()));
                let who = ask.reply.who;
                let mut fields = v_flex().id("web-fields").max_h(px(200.)).overflow_y_scroll().gap_1().text_sm();
                for change in &commit.fields {
                    let short = |t: &str| if t.is_empty() { "(empty)".to_string() } else { ideae_core::text::ellipsized(t, 300).into_owned() };
                    fields = fields.child(
                        h_flex()
                            .items_start()
                            .gap_2()
                            .child(div().flex_none().max_w(relative(0.35)).text_color(muted).whitespace_normal().child(if change.label.is_empty() { "A field".to_string() } else { change.label.clone() }))
                            .child(div().min_w_0().flex_1().whitespace_normal().child(format!("{} → {}", short(&change.old), short(&change.new)))),
                    );
                }
                v_flex()
                    .id("web-ask")
                    .gap_2()
                    .child(title(format!("The agent is about to press {} at {}", commit.what, host_of(&commit.url).unwrap_or_default())))
                    .when(commit.again, |card| card.child(div().text_sm().text_color(bad).child("The page changed since you were asked: this is how it is now.")))
                    .child(div().text_xs().text_color(muted).whitespace_normal().child(format!("Asked because {}.", commit.why)))
                    .when(!commit.around.is_empty(), |card| card.child(div().text_xs().text_color(muted).whitespace_normal().child(format!("It is in: {}", commit.around))))
                    .when(!commit.fields.is_empty(), |card| card.child(div().text_xs().text_color(muted).child("What it changed, read from the page:")).child(fields))
                    .when_some(picture.as_ref(), |card, (image, _)| card.child(img(image.clone()).max_h(px(240.)).max_w_full().object_fit(ObjectFit::Contain).rounded(px(4.)).border_1().border_color(border)))
                    .when(!goal.is_empty(), |card| card.child(quoted(&goal)))
                    .child(
                        h_flex()
                            .gap_2()
                            .justify_end()
                            .flex_wrap()
                            .child(Button::new("web-see").small().ghost().label("Show the page").on_click(cx.listener(move |this, _, window, cx| this.web_beside(tab, who, window, cx))))
                            .child(Button::new("web-no").small().label("Decline").on_click(says(Say::No)))
                            .when(commit.may_free, |row| row.child(Button::new("web-always").small().label("Allow, and ask no more for it").tooltip("This button, on this site, until this work ends").on_click(says(Say::Always))))
                            .child(Button::new("web-yes").small().map(|b| if commit.may_free { b.primary() } else { b.danger() }).label("Allow").on_click(says(Say::Yes))),
                    )
                    .into_any_element()
            }
        }
    }
}

/// The user's answer to a question.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Say {
    No,
    Yes,
    /// To look, where it asked to act.
    Look,
    /// The page without their logins.
    NoLogins,
    /// Yes, and this button is asked about no more.
    Always,
}

fn ran_none(rest: &Option<Rest>) -> bool {
    rest.is_none()
}

fn why_told(end: &End) -> String {
    match end {
        End::Failed(why) => format!("The page could not be read after: {why}"),
        _ => String::new(),
    }
}

/// The run itself, on its thread; the steps it goes on with, and whether it only looked.
fn work_in(page: &Page, work: Work, given: Option<(u64, Limits)>, files: Option<&std::path::Path>) -> (Outcome, Option<Rest>, bool) {
    let mut out = Outcome { limits: None, ran: None, saved: Vec::new(), text: Ok(String::new()), picture: None, held: None, url: String::new() };
    let (mut kept, mut looked) = (None, false);
    let (job, mut limits) = given.map_or((0, None), |(job, limits)| (job, Some(limits)));
    if let Err(e) = page.ready(LOAD) {
        out.text = Err(if page.stop.load(Ordering::SeqCst) { End::Stopped } else { End::Failed(e) });
        out.limits = limits.map(|l| (job, l));
        return (out, if let Work::Act { rest, .. } = work { Some(rest) } else { kept }, looked);
    }
    page.hear_requests();
    match work {
        Work::Open(url) => {
            looked = true;
            let went = match url {
                Some(url) => page.go(&url).and_then(|()| page.ready(LOAD).map_err(End::Failed)),
                None => Ok(()),
            };
            out.text = went.and_then(|()| page.tell(&Asked::default(), limits.as_ref()));
        }
        Work::Look { asked, picture, resized } => {
            looked = true;
            if resized {
                // The tab sends the new size with its next frames; a phone's loads the page again.
                std::thread::sleep(Duration::from_millis(600));
                let _ = page.ready(LOAD);
            }
            out.text = page.tell(&asked, limits.as_ref());
            if picture && out.text.is_ok() {
                match page.picture(asked.within, limits.as_ref()) {
                    Ok(taken) => out.picture = Some(taken),
                    Err(e) => out.text = Err(e),
                }
            }
        }
        Work::Problems => {
            out.text = match &limits {
                Some(l) => page.tell(&Asked::default(), Some(l)).map(|_| page.problems(Some(l))),
                None => Ok(page.problems(None)),
            }
        }
        Work::Act { rest, mut allowed } => {
            let mut at = rest.at;
            let mut told = Vec::new();
            let ran = loop {
                let mut ran = page.run(&rest.steps, at, limits.as_mut(), allowed.take(), files);
                told.append(&mut ran.told);
                out.saved.extend(ran.saved.take());
                if ran.end == End::Done && ran.at < rest.steps.len() {
                    at = ran.at;
                    continue;
                }
                break Ran { told, ..ran };
            };
            match &ran.end {
                End::Held(_) => {
                    if let (Some(step), Some(l)) = (rest.steps.get(ran.at), &limits) {
                        out.held = page.show_held(step, l);
                    }
                }
                End::Done | End::Failed(_) | End::Long => {
                    out.text = page.after(limits.as_ref());
                    if rest.picture && out.text.is_ok() {
                        out.picture = page.picture(0, limits.as_ref()).ok();
                    }
                }
                _ => {}
            }
            out.ran = Some(ran);
            kept = Some(rest);
        }
    }
    out.url = page.url();
    out.limits = limits.map(|l| (job, l));
    (out, kept, looked)
}
