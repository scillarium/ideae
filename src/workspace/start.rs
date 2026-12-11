//! The workspace made for its window: the state read in, the globals it sets, what it listens to, its tick, the
//! tasks of the last run.

use super::*;

impl Workspace {
    #[cfg(test)]
    pub fn new(
        repos: Vec<PathBuf>,
        agent: Option<Option<String>>,
        appearance: Option<Appearance>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with_state(state::load(), repos, agent, appearance, window, cx)
    }

    /// As `new`, with the state already read.
    pub fn with_state(
        mut saved: State,
        repos: Vec<PathBuf>,
        agent: Option<Option<String>>,
        appearance: Option<Appearance>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        saved.normalize_layers();
        // Keys an older version kept in the state go to the sealed store.
        let mut settings = saved.settings.clone();
        if settings.agents.iter_mut().fold(false, |any, p| p.seal_secrets() || any) {
            state::set_settings(settings);
        } else {
            state::init_settings(&saved.settings);
        }
        cx.background_spawn(async { crate::lsp::look_for_servers() }).detach();
        let appearance = appearance
            .or_else(|| saved.appearance.as_deref().and_then(Appearance::parse))
            .unwrap_or(Appearance::Auto);
        theme::choose(&saved.settings.theme, saved.settings.dark_theme(), cx);
        theme::set_color_blind(saved.settings.color_blind);
        theme::set_code_font(&saved.settings.code_font, cx);
        theme::set_ligatures(saved.settings.ligatures, cx);
        theme::apply(appearance, window, cx);
        crate::lsp::POWER_SAVING.store(saved.power_saving, std::sync::atomic::Ordering::Relaxed);
        crate::learn::restore(saved.learn_counts.clone());
        // A global: tests running alongside would flip it under edit.rs's test of it.
        if !cfg!(test) {
            gpui_kit::base::input::HUMP_WORDS.store(saved.settings.hump_words, std::sync::atomic::Ordering::Relaxed);
        }
        if let Some(width) = saved.side_panel_width {
            cx.set_global(SidePanelWidth(px(width)));
        }
        cx.set_global(gpui_kit::component::diff::DiffExpansionLines(saved.settings.diff_expand_lines as usize));
        #[cfg(target_os = "macos")]
        crate::mac_notify::of_the_window();
        // `IDEAE_NOTIFY="title\nbody"`: a notification at the start, for a run nobody can make one in.
        if let Ok(text) = std::env::var("IDEAE_NOTIFY") {
            let (title, body) = text.split_once('\n').unwrap_or((text.as_str(), ""));
            #[cfg(target_os = "macos")]
            eprintln!("notifications: bundle {:?}, as the app {}", crate::mac_notify::bundle(), crate::mac_notify::as_the_app());
            crate::desktop::notify_with(title, body, || eprintln!("notifications: clicked"));
        }
        // A task's Chrome can be started by its agent before any web tab is drawn.
        crate::browser::note_screen(window.scale_factor());
        let side = crate::task::SideLayout::default();
        let below = crate::task::SideLayout::with_tabs(saved.side_lower.unwrap_or(side.below), !saved.side_tabs_above);
        cx.set_global(crate::task::SideLayout { below, split: saved.side_split.map(px) });
        crate::zoom::init(saved.zoom, cx);

        let (hook_tx, hook_rx) = async_channel::unbounded::<agent::HookEvent>();
        let bridge_tx = hook_tx.clone();
        let bridge = agent::Bridge::start(move |event| {
            let _ = bridge_tx.send_blocking(event);
        })
        .inspect_err(|e| eprintln!("agent hooks off: {e}"))
        .ok();
        let agent_override = agent;
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut hook_socket = bridge.as_ref().map(|b| b.socket.clone());
        // Terminals run in the daemon, which also takes the hooks. Without
        // one (Windows, or it would not start) they run in the window.
        #[cfg(unix)]
        if std::env::var_os("IDEAE_NO_DAEMON").is_none() {
            let live = hook_tx.clone();
            let to_event = |h: crate::daemon::proto::Hook, replayed: bool| agent::HookEvent {
                replayed: replayed.then_some(h.at),
                task: h.task.into(),
                agent: h.agent,
                event: h.event,
                message: h.message,
                kind: h.kind,
                file: h.file,
                said: h.said,
                session: h.session,
                guessed: false,
                sub: h.sub,
                worktree: h.worktree,
                call: h.call,
                plan: h.plan,
            };
            match crate::daemon::client::connect(move |h| {
                let _ = live.send_blocking(to_event(h, false));
            }) {
                Some((_, earlier)) => {
                    hook_socket = Some(crate::daemon::proto::socket_path().display().to_string());
                    for h in earlier {
                        let _ = hook_tx.send_blocking(to_event(h, true));
                    }
                }
                None => eprintln!("daemon unavailable: terminals run in the window"),
            }
        }
        // This machine's projects and tasks are its store's: its daemon's, or this window's where there is none.
        let store = crate::machine::open(&mut saved);
        Self::follow_store(window, cx);
        // What ssh asks (a password, a passphrase) for a project on another machine.
        #[cfg(unix)]
        {
            let (ask_tx, ask_rx) = async_channel::unbounded::<crate::askpass::Ask>();
            if crate::askpass::socket().is_none() && !cfg!(test) {
                let _ = crate::askpass::listen(move |ask| {
                    let _ = ask_tx.send_blocking(ask);
                })
                .inspect_err(|e| eprintln!("ssh's questions not asked here: {e}"));
            }
            cx.spawn_in(window, async move |this, cx| {
                while let Ok(ask) = ask_rx.recv().await {
                    if this.update_in(cx, |this, window, cx| this.ask_for_ssh(ask, window, cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        // Chat agents' questions through ideae's MCP server, each about its
        // own worktree. Tests leave the socket to the app, but one that asks through it.
        let (mcp_tx, mcp_rx) = async_channel::unbounded::<(crate::mcp::Request, async_channel::Sender<crate::mcp::Answer>)>();
        if !cfg!(test) || std::env::var_os("IDEAE_TEST_MCP").is_some() {
            let _ = crate::mcp::listen(move |request, answer| {
                let _ = mcp_tx.send_blocking((request, answer));
            })
            .inspect_err(|e| eprintln!("ideae's MCP server off: {e}"));
        }
        cx.spawn_in(window, async move |this, cx| {
            while let Ok((request, answer)) = mcp_rx.recv().await {
                if this.update_in(cx, |this, window, cx| this.on_mcp(request, answer, window, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();

        // Reports wait until the tasks of the last run are back: one for a
        // task not loaded yet would be lost.
        let (restored_tx, restored_rx) = async_channel::bounded::<()>(1);
        cx.spawn_in(window, async move |this, cx| {
            let _ = restored_rx.recv().await;
            while let Ok(event) = hook_rx.recv().await {
                if this.update_in(cx, |this, window, cx| this.on_hook(event, window, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();

        // Search everywhere's keys where they are a modifier tapped twice: seen as keystrokes, never bound.
        let taps: Rc<std::cell::RefCell<crate::everywhere::Taps>> = Rc::default();
        let tapped = {
            let (taps, here) = (taps.clone(), window.window_handle().window_id());
            cx.intercept_keystrokes(move |event, window, cx| {
                if window.window_handle().window_id() != here {
                    return;
                }
                let keys = state::with_settings(|s| s.keys.get("search_everywhere").cloned()).unwrap_or_else(|| crate::keymap::find("search_everywhere").map(|s| s.default_keys()).unwrap_or_default());
                let Some(modifier) = crate::everywhere::tapped_modifier(&keys) else { return };
                if taps.borrow_mut().keystroke(&event.keystroke, modifier, std::time::Instant::now()) {
                    window.dispatch_action(Box::new(crate::SearchEverywhere), cx);
                }
            })
        };
        let subscriptions = vec![
            tapped,
            cx.observe_window_appearance(window, |this: &mut Self, window, cx| {
                if this.appearance == Appearance::Auto {
                    theme::apply(Appearance::Auto, window, cx);
                }
            }),
            // Leaving the window saves edited files, as JetBrains IDEs do.
            cx.observe_window_activation(window, |this: &mut Self, window, cx| {
                this.looked_at_in_view(window, cx);
                // Here, not only in render: a window left behind others may not be drawn again.
                this.sync_sysmon(&state::settings(), window, cx);
                if !window.is_window_active() {
                    this.window_left.get_or_insert_with(std::time::Instant::now);
                    for view in this.views() {
                        view.update(cx, |t, cx| t.autosave_all(cx));
                    }
                    crate::procs::trim_memory();
                } else {
                    this.window_left = None;
                    // Back at the window: the task in view has its servers again.
                    if let Some(view) = this.active_view() {
                        view.update(cx, |t, cx| t.wake_language_servers(cx));
                    }
                }
            }),
            // Every theme change, from the switcher or the OS, recolors the terminals.
            cx.observe_global::<gpui_kit::component::Theme>(|this: &mut Self, cx| {
                let colors = theme::terminal_colors(cx);
                for view in this.views() {
                    view.update(cx, |t, cx| t.set_terminal_colors(&colors, cx));
                }
            }),
            // Terminals end their whole session (the agent and whatever it
            // started in the background); nothing of a task outlives the app.
            // A restart leaves the daemon's terminals running for the next
            // window; any other quit ends them with everything else.
            cx.on_app_quit(|this: &mut Self, cx| {
                // First, whatever comes after: a window started meanwhile opens the same profiles.
                let browsers = std::thread::spawn(crate::browser::quit);
                this.save(cx);
                // Its changes to other machines' projects there before their links close.
                crate::machine::flush_remote(std::time::Duration::from_secs(3));
                if this.keep_terminals {
                    for view in this.views() {
                        view.update(cx, |t, cx| t.save_all_now(cx));
                    }
                    #[cfg(unix)]
                    for daemon in crate::daemon::client::get().into_iter().chain(crate::daemon::client::remotes()) {
                        daemon.leaving();
                    }
                } else {
                    let seen = this.hook_socket.as_ref().map(|socket| crate::procs::task_processes(None, socket)).unwrap_or_default();
                    for view in this.views() {
                        view.update(cx, |t, cx| t.shut_down_at_quit(cx));
                    }
                    this.teardown_at_quit();
                    #[cfg(unix)]
                    if let Some(daemon) = crate::daemon::client::get() {
                        daemon.shutdown();
                    }
                    // Exit ends the agents of other machines too, and ssh's links to
                    // them; the window's × leaves them.
                    // Each host at once (each waits a moment at most), what lies beyond a
                    // first host before any link to one is closed.
                    #[cfg(unix)]
                    {
                        let remotes = crate::daemon::client::remotes();
                        let ending: Vec<_> = remotes
                            .iter()
                            .cloned()
                            .map(|daemon| {
                                std::thread::spawn(move || {
                                    daemon.shutdown();
                                    daemon.close_beyond();
                                })
                            })
                            .collect();
                        for done in ending {
                            let _ = done.join();
                        }
                        for daemon in remotes {
                            daemon.close_master();
                        }
                    }
                    // Here, not on the tasks' threads: the app exits next.
                    if let Some(socket) = this.hook_socket.clone() {
                        crate::procs::end_task_strays(None, &socket, seen);
                    }
                }
                crate::procs::end_child_sessions();
                let _ = browsers.join();
                crate::predict::quit();
                crate::db::quit();
                crate::procs::end_if_stuck();
                async {}
            }),
        ];

        cx.observe_window_bounds(window, |this: &mut Self, window, _| {
            let (bounds, maximized, fullscreen) = match window.window_bounds() {
                WindowBounds::Windowed(b) => (b, false, false),
                WindowBounds::Maximized(b) => (b, true, false),
                WindowBounds::Fullscreen(b) => (b, false, true),
            };
            if let Some((asked, at)) = this.requested_origin {
                let offset = bounds.origin - asked;
                let small = offset.x.abs() < px(150.) && offset.y.abs() < px(150.);
                if at.elapsed() < std::time::Duration::from_secs(3) && !maximized && small {
                    this.origin_offset = offset;
                }
            }
            let origin = bounds.origin - this.origin_offset;
            this.window_place = Some(state::WindowPlace {
                x: f32::from(origin.x),
                y: f32::from(origin.y),
                width: f32::from(bounds.size.width),
                height: f32::from(bounds.size.height),
                maximized,
                fullscreen,
            });
        })
        .detach();

        // A clicked notification brings the window up on its task.
        let (open_task_tx, open_task_rx) = async_channel::unbounded::<(PathBuf, Option<u32>)>();
        cx.spawn_in(window, async move |this, cx| {
            while let Ok((path, question)) = open_task_rx.recv().await {
                if this.update_in(cx, |this, window, cx| {
                    window.activate_window();
                    match question {
                        Some(n) => this.show_question(&path, n, window, cx),
                        None => this.focus_task(&path, window, cx),
                    }
                }).is_err() {
                    break;
                }
            }
        })
        .detach();

        // A ticket asked for from outside (deep_link): its task, or a new one.
        let (asked_tx, asked_rx) = async_channel::unbounded::<String>();
        // Not in the tests: one process's windows would take each other's.
        if !cfg!(test) {
            crate::deep_link::connect(asked_tx);
            crate::deep_link::listen();
        }
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(line) = asked_rx.recv().await {
                if this.update_in(cx, |this, window, cx| this.open_asked(&line, window, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();

        // Closing the window the window manager's way is the same as ×.
        let closing = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            // Open transactions end with the window: asked first, the window stays meanwhile.
            let asked = closing.update(cx, |w, cx| w.ask_about_sql(window, cx, |w, _, cx| w.close_window(cx))).unwrap_or(false);
            if !asked {
                let _ = closing.update(cx, |w, cx| w.close_window(cx));
            }
            !asked
        });

        cx.observe_keystrokes(|_, _, _, _| crate::procs::input_now()).detach();
        // Saves now and then, and picks up worktrees made outside the app.
        let tick = cx.spawn_in(window, async move |this, cx| {
            let mut n = 0u32;
            loop {
                cx.background_executor().timer(std::time::Duration::from_secs(3)).await;
                n += 1;
                let alive = this.update_in(cx, |this, window, cx| {
                    this.save_later(cx);
                    this.check_build(window, cx);
                    // While an agent of the group in view works; a turn's end reads it too.
                    if this.active_group.clone().is_some_and(|group| !this.group_settled(&group, cx)) {
                        this.refresh_variant_info(false, window, cx);
                    }
                    // What malloc holds free goes back to the system now and
                    // then, not only when the window is left: one worked in
                    // all day is seldom left. A trim holds the arena the UI
                    // allocates from: only while nothing is typed. Within two
                    // minutes of something large going; every ten minutes
                    // anyway, for what many small ones left.
                    if crate::procs::quiet_for(std::time::Duration::from_secs(5)) {
                        if n % 200 == 100 {
                            crate::procs::trim_memory_later();
                        }
                        if n % 40 == 20 {
                            crate::procs::trim_memory();
                        }
                    }
                    if n == 1 {
                        this.welcome_agents(window, cx);
                        this.offer_agent_hooks(window, cx);
                    }
                    // Every six hours, the first time soon after start; a
                    // checkout's fetch is cheap, so every hour.
                    if n % 7200 == 3 || (n % 1200 == 3 && crate::update::source().is_some()) {
                        this.check_update(false, window, cx);
                    }
                    // Saving power, what only reads the local repositories
                    // runs every five minutes, not every half: the list
                    // of tasks still follows worktrees made elsewhere.
                    let saving = crate::lsp::POWER_SAVING.load(std::sync::atomic::Ordering::Relaxed);
                    let often = if saving { 100 } else { 10 };
                    if n % often == 0 {
                        this.sync_worktrees(window, cx);
                        // Tasks come and go with their worktrees.
                        if this.tell_what_is_hidden() {
                            cx.notify();
                        }
                    }
                    // Every two minutes: a battery runs down slowly.
                    if n % 40 == 5 {
                        this.look_at_battery(window, cx);
                    }
                    this.keep_awake(cx);
                    if n % 2 == 0 {
                        this.restart_lost_language_servers(cx);
                    }
                    if n % 10 == 0 {
                        this.sleep_idle_language_servers(cx);
                        this.tend_questions(window, cx);
                        this.refresh_prs(false, window, cx);
                        this.refresh_merged_branches(window, cx);
                    }
                    if n % often == 1 {
                        this.refresh_touched(false, window, cx);
                    }
                    if n % often == 4 {
                        this.refresh_usage(window, cx);
                    } else {
                        this.follow_working_plans(window, cx);
                    }
                    if n % 5 == 2 {
                        this.fetch_bases(cx);
                    }
                    // The team's settings: a minute after its file changed, five for a project elsewhere.
                    if n % 20 == 11 {
                        this.read_team_layers_of(n % 100 == 11, cx);
                        this.read_key_history(window, cx);
                    }
                    // Once a day, the first soon after start.
                    if n % 28_800 == 5 {
                        this.clean_up_archives(cx);
                    }
                    // Hourly, the first two minutes after start: new insights of each project.
                    if n % 1_200 == 40 {
                        this.count_new_insights(cx);
                    }
                    // Hourly, the first soon after start: deferred tasks whose day came.
                    if n % 1_200 == 7 {
                        this.wake_deferred(window, cx);
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        });

        let mut this = Self {
            projects: Vec::new(),
            active: None,
            sidebar: crate::sidebar::Sidebar::new(&saved, window, cx),
            presenting: saved.presenting.as_ref().map(|p| present::Presenting::new(p.kept.iter().cloned().collect(), p.since)),
            spaces: saved.spaces.clone(),
            space: saved.space_id.clone(),
            last_in_space: Default::default(),
            agent_override,
            hook_socket,
            _bridge: bridge,
            appearance,
            battery_told: false,
            awake: Default::default(),
            window_left: None,
            desk: Default::default(),
            told_unlisted: saved.told_unlisted,
            window_buttons_y: None,
            taps,
            groups: variants::Groups::new(window, cx),
            active_group: None,
            group_card: None,
            usage: Default::default(),
            usage_shown: Default::default(),
            usage_seen: Vec::new(),
            reading_usage: false,
            usage_warned: Default::default(),
            children_poll: Task::ready(()),
            children_polling: false,
            sysmon: {
                cx.new(crate::sysmon::SysMon::new)
            },
            last_saved: Default::default(),
            save_seq: 0,
            restoring: Vec::new(),
            crew: crew::Crew::from_records(&saved.crew),
            store,
            hosts: Default::default(),
            send_next_prompt: false,
            naming_tasks: Default::default(),
            fork_copies: Default::default(),
            question_usage: Default::default(),
            answer_hover: Task::ready(()),
            _subscriptions: subscriptions,
            _tick: tick,
            requested_origin: None,
            origin_offset: Point::default(),
            open_task_tx,
            window_place: saved.window.clone(),
            updates: Default::default(),
            keep_terminals: false,
            overlap: Default::default(),
            insight: Default::default(),
            fetched: Default::default(),
            ticket_trouble: Default::default(),
            build: crate::build_watch::BuildWatch::new(),
            auto: Default::default(),
            archive_dir: crate::archive::root(),
            waking: Default::default(),
            settings_opening: false,
            hook_tx: hook_tx.clone(),
        };
        this.restore(&saved, window, cx);
        this.resolve_projects(cx);
        // Tasks of before get their links once the teams' layers are read.
        this.read_team_layers(cx);
        this.read_key_history(window, cx);
        if this.tell_what_is_hidden() {
            cx.notify();
        }
        // A presentation that was on is on again, with all that goes with it.
        if this.presenting.is_some() {
            this.apply_presenting(cx);
        }

        // Repositories named on the command line join the list; the first one
        // comes into view when nothing else is.
        let mut first_cli = None;
        let repos = if repos.is_empty() && this.projects.is_empty() {
            std::env::current_dir().ok().filter(|d| git::main_worktree(d).is_some()).into_iter().collect()
        } else {
            repos
        };
        for repo in repos {
            let added = match repo.to_str().filter(|r| r.starts_with("ssh://")) {
                Some(url) => this.add_remote_project(url),
                None => this.add_project(&repo),
            };
            if let Some(ix) = added {
                first_cli.get_or_insert(ix);
            }
        }
        if this.active.is_none() {
            if let Some(ix) = first_cli {
                this.open_main(ix, window, cx);
            }
        }
        this.sync_worktrees(window, cx);
        if crate::desktop::can_list() {
            cx.spawn_in(window, async move |this, cx| {
                let desk = cx.background_spawn(async { crate::desktop::standing() }).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    this.desk = desk;
                    this.tell_unlisted(window, cx);
                    cx.notify();
                });
            })
            .detach();
        }
        // What the start found of this machine's store, said once: once the window can show it.
        if let Some(note) = crate::machine::take_note() {
            cx.spawn_in(window, async move |_, cx| {
                let _ = cx.update(|window, cx| window.push_notification(Notification::warning(note).title("Your tasks"), cx));
            })
            .detach();
        }
        // The daemon of a login that ended, replaced at this start: why its agents ended.
        #[cfg(unix)]
        if crate::daemon::client::REPLACED_ANOTHER_LOGIN.swap(false, std::sync::atomic::Ordering::Relaxed) {
            let note = "The terminals' daemon was left from a login that ended: no network there, and new terminals could not start. It was replaced and its terminals ended; agents go on with their conversations when started again.";
            cx.spawn_in(window, async move |_, cx| {
                let _ = cx.update(|window, cx| window.push_notification(Notification::info(note).title("Daemon of an earlier login"), cx));
            })
            .detach();
        }
        // A panic of the run before, said once.
        cx.spawn_in(window, async move |_, cx| {
            let Some((said, log)) = cx.background_spawn(async { crate::crash::take_last() }).await else { return };
            let _ = cx.update(|window, cx| {
                window.push_notification(Notification::error(format!("{said}\n{}", log.display())).title("ideae ended unexpectedly last time"), cx);
            });
        })
        .detach();
        // The other tasks of the last run come back a few milliseconds' worth
        // at a time, the window drawn in between: it is there with the task in
        // view, and not a frame is spent on each of the rest.
        cx.spawn_in(window, async move |this, cx| {
            loop {
                yield_now().await;
                let more = this.update_in(cx, |this, window, cx| {
                    let began = std::time::Instant::now();
                    while began.elapsed() < std::time::Duration::from_millis(6) {
                        let Some(path) = this.restoring.pop() else { break };
                        this.load(&path, window, cx);
                    }
                    cx.notify();
                    !this.restoring.is_empty()
                });
                if !matches!(more, Ok(true)) {
                    break;
                }
            }
            // Sessions no task shows any more (closed while the window was gone),
            // once every task's tabs are back: a task whose files are still being
            // read has not made its shells' and services' tabs yet. Not at all if
            // that takes long (a stalled disk): a session too many is left running.
            #[cfg(unix)]
            {
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
                loop {
                    let Ok(waiting) = this.update(cx, |this, cx| this.views().iter().any(|v| v.read(cx).is_restoring())) else { return };
                    if !waiting || std::time::Instant::now() > deadline {
                        break;
                    }
                    cx.background_executor().timer(std::time::Duration::from_millis(50)).await;
                }
                let _ = this.update(cx, |this, cx| {
                    if this.views().iter().any(|v| v.read(cx).is_restoring()) {
                        return;
                    }
                    if let Some(daemon) = crate::daemon::client::get() {
                        let keep = this.views().iter().flat_map(|v| v.read(cx).sessions(cx)).collect();
                        daemon.prune(keep);
                    }
                });
            }
            // Reports for a question's agent go to its tab, restored with the files.
            drop(restored_tx);
        })
        .detach();

        // Debug aid for runs nobody types in: IDEAE_KEYS="wait:8 ctrl-n g r e"
        // presses those keys in the window, a pause where one is asked.
        if let Ok(keys) = std::env::var("IDEAE_KEYS") {
            // The parser keeps what it is given: once per run, it may.
            let keys: &'static str = keys.leak();
            cx.spawn_in(window, async move |_, cx| {
                for key in keys.split_whitespace() {
                    let pause = key.strip_prefix("wait:").and_then(|secs| secs.parse::<f32>().ok());
                    cx.background_executor().timer(std::time::Duration::from_secs_f32(pause.unwrap_or(0.08))).await;
                    if let (None, Ok(mut stroke)) = (pause, Keystroke::parse(key)) {
                        // A key alone is also the character it types.
                        if key.chars().count() == 1 {
                            stroke.key_char = Some(key.to_string());
                        } else if key == "space" {
                            stroke.key_char = Some(" ".to_string());
                        }
                        let handled = cx.update(|window, cx| window.dispatch_keystroke(stroke, cx));
                        if std::env::var_os("IDEAE_DEBUG").is_some() {
                            eprintln!("key {key} -> {handled:?}");
                        }
                    }
                }
            })
            .detach();
        }

        if let Some(view) = this.active_view() {
            view.update(cx, |t, cx| {
                // Debug aid for headless screenshots: IDEAE_OPEN=path:line.
                if let Ok(spec) = std::env::var("IDEAE_OPEN") {
                    let (path, line) = spec.rsplit_once(':').unwrap_or((spec.as_str(), "1"));
                    let line = line.parse::<u32>().unwrap_or(1).saturating_sub(1);
                    t.open_file_as(path.into(), line, 0, crate::task::OpenAs::Kept, window, cx);
                }
                // Debug aid for headless screenshots: IDEAE_URL opens a browser tab.
                if let Ok(url) = std::env::var("IDEAE_URL") {
                    t.open_browser(&url, window, cx);
                }
            });
        }
        // Debug aid for runs nobody clicks in: IDEAE_NEW_TASK="title\nprompt"
        // starts a task in the first project, in IDEAE_VARIANTS variants.
        // Several are parted by a line "---"; "project: title" puts one in
        // the project of that name.
        if let (Ok(tasks), false) = (std::env::var("IDEAE_NEW_TASK"), this.projects.is_empty()) {
            for task in tasks.split("\n---\n") {
                let (title, prompt) = task.split_once('\n').unwrap_or((task, ""));
                let (project, title) = match title.split_once(": ") {
                    Some((name, rest)) if let Some(pi) = this.projects.iter().position(|p| p.name == name.trim()) => (pi, rest),
                    _ => (0, title),
                };
                let variants = std::env::var("IDEAE_VARIANTS").ok().and_then(|n| n.parse::<usize>().ok()).unwrap_or(1).clamp(1, variants::MOST);
                // IDEAE_AGENTS="claude,codex": the agent of each, by profile id.
                let agents = std::env::var("IDEAE_AGENTS").map(|a| a.split(',').map(|id| id.trim().to_string()).collect()).unwrap_or_default();
                this.create_task(project, title.trim().to_string(), prompt.trim().to_string(), vec![String::new(); variants], agents, window, cx);
            }
        }
        this
    }
}
