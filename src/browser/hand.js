// What an agent sees of a document and does in it (browser/hand.rs), in a
// world of its own: the page shares the elements, not these functions. One
// in each frame. An element keeps its number for as long as it is there, so
// an agent can act on what it was told a while ago; numbers start where the
// page's last ones ended and are never given twice.
(() => {
  if (globalThis.__hand) return;
  const numbers = new WeakMap(), elements = new Map();
  let next = 1;
  const cut = (text, most) => {
    const flat = (text || "").replace(/\s+/g, " ").trim();
    if (flat.length <= most) return flat;
    return Array.from(flat.slice(0, most * 2)).slice(0, most).join("") + "…";
  };
  const number = (el) => {
    let n = numbers.get(el);
    if (!n) {
      n = next++;
      numbers.set(el, n);
      elements.set(n, new WeakRef(el));
    }
    return n;
  };
  const element = (n) => {
    const el = elements.get(n)?.deref();
    return el && el.isConnected ? el : null;
  };

  let changed = performance.now();
  new MutationObserver(() => { changed = performance.now(); }).observe(document, { subtree: true, childList: true, characterData: true, attributes: true });

  // The children as they are drawn: a shadow root's, a slot's.
  const children = (el) => {
    if (el.shadowRoot) return el.shadowRoot.childNodes;
    if (el.localName === "slot") {
      const given = el.assignedNodes({ flatten: true });
      if (given.length) return given;
    }
    return el.childNodes;
  };
  const parent = (el) => el.assignedSlot || el.parentElement || (el.getRootNode().host ?? null);
  const drawn = (el) => getComputedStyle(el).display === "contents" || el.checkVisibility();
  const seen = (el) => el.checkVisibility({ visibilityProperty: true });

  const SKIPPED = /^(script|style|noscript|template|head|meta|link|title|object|embed)$/;
  const HELD = /^(button|submit|reset|image)$/;
  const PICKED = /^(date|time|datetime-local|month|week|color|range)$/;
  const LANDMARKS = /^(navigation|main|dialog|alertdialog|form|table|grid|treegrid|region|tabpanel|menu|menubar|listbox|toolbar|tablist|tree|search|alert|status|banner|contentinfo|complementary|article)$/;
  const WORKED = /^(link|button|textbox|searchbox|combobox|checkbox|radio|switch|slider|spinbutton|tab|menuitem|menuitemcheckbox|menuitemradio|option|treeitem|gridcell-button|file|date|summary)$/;

  const WORKS = "a[href],button,input,select,textarea,[role=button],[role=link],[role=checkbox],[role=switch],[role=menuitem],[role=tab],[role=option],[contenteditable=true]";

  const editable = (el) => el.isContentEditable && !(el.parentElement && el.parentElement.isContentEditable);
  const roleOf = (el) => {
    const said = (el.getAttribute("role") || "").trim().split(/\s+/)[0].toLowerCase();
    if (said && said !== "presentation" && said !== "none" && said !== "generic") return said;
    switch (el.localName) {
      case "a": case "area": return el.hasAttribute("href") ? "link" : "";
      case "button": return "button";
      case "summary": return "summary";
      case "select": return el.multiple || el.size > 1 ? "listbox" : "combobox";
      case "textarea": return "textbox";
      case "input":
        if (el.type === "hidden") return "";
        if (HELD.test(el.type)) return "button";
        if (el.type === "checkbox" || el.type === "radio" || el.type === "file") return el.type;
        if (el.type === "range") return "slider";
        if (PICKED.test(el.type)) return "date";
        return el.type === "search" ? "searchbox" : el.type === "number" ? "spinbutton" : "textbox";
      case "h1": case "h2": case "h3": case "h4": case "h5": case "h6": return "heading";
      case "nav": return "navigation";
      case "main": case "dialog": case "form": case "table": case "article": return el.localName;
      case "tr": return "row";
      case "img": return "image";
      case "iframe": case "frame": return "frame";
    }
    return editable(el) ? "textbox" : "";
  };
  // Once a password's, always one: a page shows it by making its field a text's.
  const passwords = new WeakSet();
  const password = (el) => {
    if (el.localName !== "input") return false;
    if (el.type === "password") passwords.add(el);
    return passwords.has(el);
  };
  const code = (el) => {
    if (el.localName !== "input" || !/^(text|tel|number|password)$/.test(el.type)) return false;
    if (/(^|\s)one-time-code(\s|$)/.test(el.autocomplete || "")) return true;
    const called = `${el.name} ${el.id} ${el.getAttribute("aria-label") || ""}`.toLowerCase();
    return /(^|[^a-z])(otp|totp|2fa|mfa|passcode|one[-_ ]?time[-_ ]?(code|password)|verification[-_ ]?code)([^a-z]|$)/.test(called) && !(el.maxLength > 12);
  };
  const secret = (el) => password(el) || code(el) || (el.localName === "input" && (/(^|\s)(current-password|new-password|cc-number|cc-csc|cc-exp\S*)(\s|$)/.test(el.autocomplete || "") || /(^|[^a-z])(cvv|cvc|csc|pin)([^a-z]|$)/i.test(`${el.name} ${el.id}`)));
  const isField = (el) => /^(input|textarea|select)$/.test(el.localName) || el.isContentEditable;

  // The words in an element as they are read: not its hidden parts, not an icon's.
  const wordsOf = (el, most = 200) => {
    let text = "";
    const take = (n) => {
      if (text.length > most * 2) return;
      if (n.nodeType === 3) { text += n.data; return; }
      if (n.nodeType !== 1 || SKIPPED.test(n.localName) || n.getAttribute("aria-hidden") === "true" || !drawn(n)) return;
      if (n.localName === "img") { text += " " + (n.alt || "") + " "; return; }
      if (n.localName === "svg") { text += " " + (n.querySelector("title")?.textContent || n.getAttribute("aria-label") || "") + " "; return; }
      if (n !== el && (n.localName === "select" || n.localName === "textarea")) return;
      const inline = getComputedStyle(n).display.startsWith("inline");
      if (!inline) text += " ";
      for (const c of children(n)) take(c);
      if (!inline) text += " ";
    };
    take(el);
    return cut(text, most);
  };
  const nameOf = (el) => {
    const ids = el.getAttribute("aria-labelledby");
    if (ids) {
      const root = el.getRootNode();
      const said = cut(ids.split(/\s+/).map((id) => root.getElementById?.(id)?.textContent || "").join(" "), 160);
      if (said) return said;
    }
    const label = cut(el.getAttribute("aria-label"), 160);
    if (label) return label;
    if (el.localName === "input" && HELD.test(el.type)) return cut(el.value || el.alt || el.title || (el.type === "submit" ? "Submit" : el.type), 160);
    if (isField(el)) {
      const labels = el.labels ? cut([...el.labels].map((l) => wordsOf(l)).join(" "), 160) : "";
      return labels || cut(el.getAttribute("placeholder") || el.title || el.getAttribute("name") || "", 160);
    }
    if (el.localName === "img") return cut(el.alt || el.title, 160);
    return wordsOf(el, 160) || cut(el.title || el.querySelector?.("[aria-label]")?.getAttribute("aria-label") || el.getAttribute("data-tooltip") || "", 160);
  };
  const valueOf = (el) => {
    if (secret(el)) return el.value ? "(hidden)" : "";
    if (el.localName === "select") return cut([...el.selectedOptions].map((o) => o.label || o.text).join(", "), 300);
    if (el.type === "checkbox" || el.type === "radio") return el.checked ? "on" : "off";
    if (el.type === "file") return [...el.files].map((f) => f.name).join(", ");
    if (typeof el.value === "string" && /^(input|textarea)$/.test(el.localName)) return el.value;
    if (el.isContentEditable) return el.innerText || "";
    const pressed = el.getAttribute("aria-checked") ?? el.getAttribute("aria-pressed");
    return pressed === null ? "" : pressed === "true" ? "on" : pressed === "mixed" ? "partly" : "off";
  };
  const statesOf = (el) => {
    const out = [], is = (name) => el.getAttribute("aria-" + name);
    if (el.disabled || is("disabled") === "true" || el.matches?.(":disabled")) out.push("disabled");
    if (el.readOnly || is("readonly") === "true") out.push("read only");
    if (el.required || is("required") === "true") out.push("required");
    if (is("invalid") === "true") out.push("invalid");
    if (el.type === "checkbox" || el.type === "radio" || is("checked") !== null) out.push(el.checked || is("checked") === "true" ? "checked" : is("checked") === "mixed" || el.indeterminate ? "partly checked" : "not checked");
    if (is("pressed") !== null) out.push(is("pressed") === "true" ? "pressed" : "not pressed");
    if (is("selected") === "true") out.push("selected");
    if (is("current") && is("current") !== "false") out.push("current");
    if (is("expanded") !== null) out.push(is("expanded") === "true" ? "open" : "closed");
    else if (el.localName === "summary" && el.parentElement?.localName === "details") out.push(el.parentElement.open ? "open" : "closed");
    if (is("haspopup") && is("haspopup") !== "false") out.push("has a menu");
    if (el === el.getRootNode().activeElement && el !== document.body) out.push("focused");
    return out;
  };

  // The document (or what is under `root`) as lines: `[depth, text, frame's number]`.
  const look = ({ start, within, whole, most }) => {
    next = Math.max(next, start);
    const lines = [];
    let size = 0, words = "", kept = false, full = false, behind = false;
    const line = (depth, text, frame) => {
      if (full) return;
      size += text.length + depth * 2;
      if (size > most) { full = true; return; }
      lines.push([depth, text, frame || 0]);
    };
    const flush = (depth) => {
      // As it stands in a <pre>, else as it reads; long, in as many lines as it takes.
      const text = kept ? words.trimEnd() : words.replace(/\s+/g, " ").trim();
      words = "";
      kept = false;
      if (text.length <= 600) { if (text.trim()) line(depth, text); return; }
      for (const part of text.match(/[^]{1,600}(?=\s|$)|[^]{600}/gu) || []) if (part.trim()) line(depth, part.trim());
    };
    const quoted = (name) => (name ? " " + JSON.stringify(name) : "");
    const row = (el, depth, mute, over) => {
      // A row of short text on one line; what can be worked in it, and long text, under it.
      const cursor = getComputedStyle(el).cursor, pressed = (cursor === "pointer" && over !== "pointer") || el.hasAttribute("onclick");
      const cells = [], under = [];
      for (const c of el.children) {
        if (!drawn(c)) continue;
        const text = workable(c, cursor) ? "" : wordsOf(c, 301);
        if (text && text.length <= 300) cells.push(text);
        else if (text || workable(c, cursor)) under.push(c);
      }
      line(depth, "row" + (pressed ? ` [e${number(el)}]` : "") + (cells.length ? ": " + cells.join(" | ") : ""));
      for (const c of under) { walk(c, depth + 1, mute, cursor); flush(depth + 1); }
    };
    const workable = (c, over) => {
      if (c.matches(WORKS) || c.querySelector(WORKS)) return true;
      let left = 40;
      for (const e of c.querySelectorAll("*")) {
        if (!left--) return false;
        if (over !== "pointer" && getComputedStyle(e).cursor === "pointer") return true;
      }
      return over !== "pointer" && getComputedStyle(c).cursor === "pointer";
    };
    const walk = (n, depth, mute, over) => {
      if (full) return;
      if (n.nodeType === 3) {
        if (mute) return;
        if (n.data.trim().includes("\n") && n.parentElement && /^pre|^break/.test(getComputedStyle(n.parentElement).whiteSpace)) {
          const parts = n.data.split("\n");
          parts.forEach((part, i) => { kept = true; words += part; if (i + 1 < parts.length) flush(depth); });
        } else words += n.data;
        return;
      }
      if (n.nodeType !== 1 || SKIPPED.test(n.localName)) return;
      const el = n, style = getComputedStyle(el);
      if (style.display === "none" || !drawn(el)) return;
      if (el.getAttribute("aria-hidden") === "true" && !el.contains(el.ownerDocument.activeElement)) return;
      const block = !/^(inline|contents)/.test(style.display);
      if (block) flush(depth);
      const visible = style.visibility === "visible";
      const role = roleOf(el);
      const below = (d, m) => { for (const c of children(el)) walk(c, d, m, style.cursor); flush(d); };
      if (role === "frame") {
        flush(depth);
        const box = el.getBoundingClientRect();
        if (visible && box.width > 2 && box.height > 2) line(depth, `frame${quoted(cut(el.title || el.name, 80))} [e${number(el)}]`, number(el));
        return;
      }
      if (el.localName === "svg") {
        const said = cut(el.getAttribute("aria-label") || el.querySelector("title")?.textContent, 80);
        if (said && !mute) words += " " + said + " ";
        return;
      }
      if (role === "image") {
        const alt = cut(el.alt || el.getAttribute("aria-label"), 120);
        if (alt && !mute) { flush(depth); line(depth, "image" + quoted(alt)); }
        return;
      }
      if (el.localName === "label" && el.control) {
        const control = el.control;
        // A field drawn by its label alone: the label is what is worked.
        if (!drawn(control) && /^(checkbox|radio|file)$/.test(control.type)) {
          flush(depth);
          line(depth, [control.type + quoted(wordsOf(el, 160)) + ` [e${number(el)}]`, ...statesOf(control)].join(", "));
          return;
        }
        return below(depth, true);
      }
      if (role === "heading") {
        flush(depth);
        line(depth, `heading ${el.getAttribute("aria-level") || el.localName.slice(1) || ""}${quoted(wordsOf(el, 400))}`);
        return below(depth + 1, true);
      }
      if (role === "row" && el.children.length) { flush(depth); return row(el, depth, mute, over); }
      const clickable = !role && visible && !el.isContentEditable && el.localName !== "body" && el.localName !== "html" &&
        ((style.cursor === "pointer" && over !== "pointer") || el.hasAttribute("onclick"));
      if (visible && (WORKED.test(role) || clickable)) {
        flush(depth);
        const field = isField(el);
        const name = nameOf(el), nested = !field && el.querySelector(WORKS);
        const large = !field && (nested || wordsOf(el, 200).length > 160);
        let text = (role || "clickable") + quoted(large ? cut(name, 80) : name) + ` [e${number(el)}]`;
        if (field && !/^(checkbox|radio)$/.test(el.type)) {
          const value = el === root ? Array.from(valueOf(el)).slice(0, 12000).join("") : cut(valueOf(el), 300);
          if (value) text += " = " + JSON.stringify(value);
        }
        if (role === "link" && el.href) {
          const href = el.href.startsWith(location.origin + "/") ? el.href.slice(location.origin.length) : el.href;
          text += " → " + cut(href, 160);
        }
        const states = statesOf(el);
        if (states.length) text += ", " + states.join(", ");
        if (el.localName === "select") {
          const options = [...el.options];
          text += "; options: " + options.slice(0, 40).map((o) => JSON.stringify(cut(o.label || o.text, 60)) + (o.disabled ? " (disabled)" : "")).join(", ") + (options.length > 40 ? `, … ${options.length} in all` : "");
        }
        line(depth, text);
        if (large) below(depth + 1, !!mute || (!clickable && name.length <= 80));
        return;
      }
      if (LANDMARKS.test(role) && visible) {
        flush(depth);
        const at = lines.length;
        line(depth, role + quoted(cut(el.getAttribute("aria-label") || (el.getAttribute("aria-labelledby") ? nameOf(el) : ""), 100)));
        below(depth + 1, mute);
        // Nothing in it to tell of.
        if (lines.length === at + 1 && !full) lines.pop();
        return;
      }
      if (el.localName === "br") { if (!mute) words += " "; return; }
      if (el.localName === "li" && !mute) words += "• ";
      below2(el, depth, visible ? mute : true, style.cursor, block);
    };
    const below2 = (el, depth, mute, cursor, block) => {
      for (const c of children(el)) walk(c, depth, mute, cursor);
      if (block) flush(depth);
    };
    let root = document.body;
    const roots = [];
    if (within) {
      root = element(within);
      if (!root) return { gone: true, next };
    } else if (!whole) {
      const shown = (el) => { const b = boxOf(el); return !b || (b.right > 0 && b.bottom > 0 && b.left < innerWidth && b.top < innerHeight); };
      const over = [...document.querySelectorAll('dialog:modal, [aria-modal="true"]')].filter((el) => seen(el) && shown(el)).pop();
      if (over) {
        root = over;
        behind = true;
        // A list or a menu of the dialog's is often put beside it in the page, over it.
        for (const el of document.querySelectorAll("[role=listbox],[role=menu],[role=tree],[role=grid],[role=dialog],[popover]")) {
          const b = !over.contains(el) && !el.contains(over) && seen(el) ? boxOf(el) : null;
          if (!b || roots.some((r) => r.contains(el))) continue;
          const hit = under(Math.min(innerWidth - 1, Math.max(0, b.x + b.width / 2)), Math.min(innerHeight - 1, Math.max(0, b.y + Math.min(b.height / 2, 20))));
          if (hit && holds(el, hit)) roots.push(el);
        }
      }
    }
    if (root) roots.unshift(root);
    for (const r of roots) { walk(r, 0, false, ""); flush(0); }
    return { lines, next, full, behind, title: document.title, scroll: [Math.round(scrollY), innerHeight, document.documentElement?.scrollHeight ?? 0] };
  };

  const wait = (ms) => new Promise((done) => setTimeout(done, ms));
  const boxOf = (el) => {
    // A link over two lines: its largest part, not the room between them.
    let best = null;
    for (const r of el.getClientRects()) if (!best || r.width * r.height > best.width * best.height) best = r;
    return best && best.width > 0 && best.height > 0 ? best : null;
  };
  const under = (x, y) => {
    let hit = document.elementFromPoint(x, y);
    while (hit && hit.shadowRoot) {
      const deeper = hit.shadowRoot.elementFromPoint(x, y);
      if (!deeper || deeper === hit) break;
      hit = deeper;
    }
    return hit;
  };
  const holds = (el, inner) => { for (let n = inner; n; n = parent(n)) if (n === el) return true; return false; };
  const saidShort = (el) => `<${el.localName}${el.id ? "#" + el.id : ""}>` + (wordsOf(el, 40) ? " " + JSON.stringify(wordsOf(el, 40)) : "");

  // Within an element, another that takes the press for itself.
  const within = (el, hit) => {
    for (let n = hit; n && n !== el; n = parent(n)) {
      if (n === el.control || !n.matches(WORKS + ",iframe,frame,summary,[onclick]") || roleOf(n) === roleOf(el)) continue;
      if (n.localName === "input" && !HELD.test(n.type) && (/^(option|treeitem|menuitemcheckbox|menuitemradio|combobox|searchbox)$/.test(roleOf(el)) || !/^(checkbox|radio|file)$/.test(n.type))) continue;
      return n;
    }
    return null;
  };
  // Where to press an element: scrolled into view, still, with nothing over it.
  const place = async (n, plain, again) => {
    let el = element(n);
    if (!el) return { gone: true };
    let box = boxOf(el);
    // Drawn by what is in it, or by its label.
    if (!box) for (const c of el.querySelectorAll("*")) if ((box = boxOf(c))) { el = c; break; }
    if (!box && el.labels?.length) { el = el.labels[0]; box = boxOf(el); }
    if (!box) return { why: "it is not drawn now" };
    const inView = (b) => b.top >= 0 && b.left >= 0 && b.bottom <= innerHeight && b.right <= innerWidth;
    if (again || !inView(box)) { el.scrollIntoView({ block: "center", inline: "center", behavior: "instant" }); await wait(40); }
    for (let i = 0; i < 12; i++) {
      const before = boxOf(el);
      await wait(30);
      box = boxOf(el);
      if (!box) return { why: "it is not drawn now" };
      if (before && Math.abs(before.x - box.x) < 1 && Math.abs(before.y - box.y) < 1) break;
    }
    const at = { box: [box.x, box.y, box.width, box.height] };
    if (plain) return at;
    const left = Math.max(box.left, 0), right = Math.min(box.right, innerWidth), top = Math.max(box.top, 0), bottom = Math.min(box.bottom, innerHeight);
    if (right <= left || bottom <= top) return { why: "it cannot be scrolled into view" };
    let over = null, inner = null;
    for (const [fx, fy] of [[0.5, 0.5], [0.2, 0.5], [0.8, 0.5], [0.5, 0.2], [0.5, 0.8]]) {
      const x = left + (right - left) * fx, y = top + (bottom - top) * fy;
      const hit = under(x, y);
      // Its own label over a field presses the field.
      const own = hit && hit.closest && hit.closest("label")?.control === el;
      if (hit && (own || holds(el, hit))) {
        const taken = own ? null : within(el, hit);
        if (!taken) return Object.assign(at, { x, y });
        inner = taken;
        continue;
      }
      over = over || hit;
    }
    if (inner) return { why: `${saidShort(inner)} in it takes the press: act on that one` };
    // Under a header that stays, as it was scrolled to: in the middle, once.
    if (!again) return place(n, plain, true);
    // A box drawn by its label, itself not seen.
    for (const label of el.labels || []) {
      const b = boxOf(label), x = b && b.x + Math.min(b.width / 2, 12), y = b && b.y + b.height / 2;
      const hit = b && under(x, y);
      if (hit && holds(label, hit) && !within(label, hit)) return { box: [b.x, b.y, b.width, b.height], x, y };
    }
    return { why: over ? `${saidShort(over)} is over it` : "nothing can be pressed there" };
  };

  // What an element is, for the rules on what is asked of the user before it is pressed.
  const judge = (n) => {
    const el = element(n);
    if (!el) return { gone: true };
    const link = el.closest("a[href]"), form = el.form || el.closest("form"), type = (el.type || "").toLowerCase();
    const control = el.localName === "label" ? el.control : null;
    const flat = (url) => url.split("#")[0];
    // A form that asks for another page, and sends nothing: not one a script takes for its own.
    const goes = () => {
      const to = form.getAttribute("action");
      if (!to || form.method !== "get" || el.hasAttribute("formmethod") || el.hasAttribute("formaction")) return false;
      try { return flat(new URL(to, document.baseURI).href) !== flat(location.href); } catch { return false; }
    };
    const row = el.parentElement?.closest("tr,li,[role=row],[role=listitem],dialog,[role=dialog],article");
    return {
      here: !!link && flat(link.href) === flat(location.href),
      takes: isField(el) && !HELD.test(type) || /^(slider|spinbutton|listbox|combobox|radio|radiogroup|switch|option|grid|gridcell|tree|treeitem|menuitemradio)$/.test(roleOf(el)),
      around: row ? wordsOf(row, 240) : "",
      role: control ? roleOf(control) : roleOf(el), name: control ? wordsOf(el, 160) : nameOf(el), tag: el.localName, type: control ? control.type : type,
      href: link && !el.closest("button,[role=button]") ? link.href : "",
      away: !!(link && link.target && !/^_(self|top|parent)$/.test(link.target)),
      submits: !!form && ((el.localName === "button" && (type === "submit" || !type)) || (el.localName === "input" && (type === "submit" || type === "image"))),
      asks: !!form && (goes() || !!form.closest("search,[role=search]")),
      search: type === "search" || el.getAttribute("role") === "searchbox" || !!el.closest("search,[role=search]"),
      menu: (el.hasAttribute("aria-haspopup") && el.getAttribute("aria-haspopup") !== "false") || el.hasAttribute("aria-expanded"),
      many: el.localName === "textarea" || el.isContentEditable,
      editable: isField(el) && !HELD.test(type) && !/^(checkbox|radio|file)$/.test(type) && el.localName !== "select",
      select: el.localName === "select", picked: el.localName === "input" && PICKED.test(type), secret: secret(el),
      off: !!(el.disabled || el.getAttribute("aria-disabled") === "true" || el.matches(":disabled")), frame: el.localName === "iframe",
      on: control ? control.checked : typeof el.checked === "boolean" && /^(checkbox|radio)$/.test(type) ? el.checked : el.getAttribute("aria-checked") === "true" || el.getAttribute("aria-pressed") === "true",
    };
  };
  const read = (n) => { const el = element(n); return el ? { name: nameOf(el), value: valueOf(el.localName === "label" && el.control ? el.control : el) } : null; };

  // The keyboard into a field, all of what is in it selected; `keep`: as it was left.
  const focus = (n, keep) => {
    const el = element(n);
    if (!el) return { gone: true };
    if (!keep || el.getRootNode().activeElement !== el) el.focus();
    const now = el.getRootNode().activeElement;
    if (now !== el) return { held: false };
    if (keep) return { held: document.hasFocus() };
    if (typeof el.select === "function") el.select();
    else if (el.isContentEditable) { const range = document.createRange(); range.selectNodeContents(el); const s = getSelection(); s.removeAllRanges(); s.addRange(range); }
    return { held: true, empty: !valueOf(el) };
  };
  const focused = (start) => {
    next = Math.max(next, start);
    if (!document.hasFocus()) return 0;
    let el = document.activeElement;
    while (el?.shadowRoot?.activeElement) el = el.shadowRoot.activeElement;
    return el && el !== document.body ? number(el) : 0;
  };
  const tell = (el) => { for (const type of ["input", "change"]) el.dispatchEvent(new Event(type, { bubbles: true, composed: true })); };
  const choose = (n, wanted) => {
    const el = element(n);
    if (!el) return { gone: true };
    if (el.localName !== "select") return { why: "it is not a list of options: click it, look, and click the option" };
    const options = [...el.options], flat = (s) => s.replace(/\s+/g, " ").trim().toLowerCase();
    const found = wanted.map((w) => options.find((o) => flat(o.label || o.text) === flat(w)) || options.find((o) => o.value === w) || options.find((o) => flat(o.label || o.text).includes(flat(w))));
    const lost = wanted.filter((_, i) => !found[i]);
    if (lost.length) return { why: `it has no option ${JSON.stringify(lost[0])}; it has: ${options.slice(0, 40).map((o) => JSON.stringify(cut(o.label || o.text, 60))).join(", ")}` };
    if (found.some((o) => o.disabled)) return { why: "that option is disabled" };
    el.focus();
    if (el.multiple) for (const o of options) o.selected = found.includes(o); else el.selectedIndex = options.indexOf(found[0]);
    tell(el);
    return { value: valueOf(el) };
  };
  const set = (n, value) => {
    const el = element(n);
    if (!el) return { gone: true };
    el.focus();
    // The setter of its kind, not one a framework put over it to hear of changes.
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(el, value);
    if (el.value !== value && !(parseFloat(el.value) === parseFloat(value))) return { why: `it does not take ${JSON.stringify(value)}: a ${el.type} is written ${({ date: "YYYY-MM-DD", time: "HH:MM", "datetime-local": "YYYY-MM-DDTHH:MM", month: "YYYY-MM", week: "YYYY-W01", color: "#rrggbb" })[el.type] || "as a number in its range"}` };
    tell(el);
    return { value: el.value };
  };
  const scroll = (n, dx, dy) => {
    let el = n ? element(n) : null;
    if (n && !el) return { gone: true };
    if (n && !dx && !dy) { el.scrollIntoView({ block: "center", behavior: "instant" }); return { at: "in view" }; }
    const scrolls = (e) => e.scrollHeight > e.clientHeight + 4 && /(auto|scroll|overlay)/.test(getComputedStyle(e).overflowY);
    while (el && !scrolls(el)) el = parent(el);
    if (!el && !n && (document.scrollingElement?.scrollHeight ?? 0) <= innerHeight + 4) {
      // The page's own scrolling is often a part of it: the largest.
      for (const e of document.querySelectorAll("*")) if (scrolls(e) && drawn(e) && (!el || e.clientWidth * e.clientHeight > el.clientWidth * el.clientHeight)) el = e;
    }
    el = el || document.scrollingElement;
    if (!el) return { at: "nothing: the page is empty" };
    const before = [el.scrollLeft, el.scrollTop];
    el.scrollBy({ left: dx * el.clientWidth, top: dy * el.clientHeight, behavior: "instant" });
    if (before[0] === el.scrollLeft && before[1] === el.scrollTop) return { at: "its end: it does not scroll further" };
    return { at: `${Math.round(el.scrollTop)} of ${Math.max(0, el.scrollHeight - el.clientHeight)}` };
  };
  // A password or a code is asked for: a sign-in's page, the user's to fill in.
  const signin = () => {
    const find = (root) => {
      for (const el of root.querySelectorAll("input")) if ((password(el) || code(el) || /(^|\s)current-password(\s|$)/.test(el.autocomplete || "")) && seen(el) && boxOf(el)) return true;
      for (const el of root.querySelectorAll("*")) if (el.shadowRoot && find(el.shadowRoot)) return true;
      return false;
    };
    return find(document);
  };
  const inner = (n) => { const el = element(n), b = el?.getBoundingClientRect(); if (!b) return null; const s = getComputedStyle(el), left = parseFloat(s.paddingLeft); return [b.x + el.clientLeft + left, b.y + el.clientTop + parseFloat(s.paddingTop), el.clientWidth - left - parseFloat(s.paddingRight)]; };

  const has = (text) => {
    const wanted = text.toLowerCase();
    if ((document.body?.innerText || "").toLowerCase().includes(wanted)) return true;
    const find = (root) => {
      for (const el of root.querySelectorAll("*")) {
        if (!el.shadowRoot || !drawn(el)) continue;
        for (const c of el.shadowRoot.children) if ((c.innerText || "").toLowerCase().includes(wanted)) return true;
        if (find(el.shadowRoot)) return true;
      }
      return false;
    };
    return find(document);
  };

  globalThis.__hand = {
    look, place, judge, read, focus, focused, choose, set, scroll, signin, inner, element,
    clear: (n, x, y) => under(x, y) === element(n),
    of: (el) => numbers.get(el) || 0,
    has,
    quiet: () => [document.readyState !== "loading", performance.now() - changed],
    view: () => [innerWidth, innerHeight, devicePixelRatio, scrollX, scrollY],
  };
})()
