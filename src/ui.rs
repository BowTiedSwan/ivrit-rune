use rune::{col, el, row, text, Align, Color, Cursor, Cx, El, Family, Link, LinkPaint, ScrollSpec, Span};
use rune::tok::TextStyle;
use crate::{app::{Page, State, TOPICS}, scheduler::Rating};

fn c(hex: &str) -> Color { rune::color::hex(hex).unwrap_or(Color::WHITE) }
fn bg() -> Color { c("#131715") }
fn panel() -> Color { c("#1c221f") }
fn line() -> Color { c("#303a33") }
fn ink() -> Color { c("#f0f1e9") }
fn muted() -> Color { c("#9ea99f") }
fn green() -> Color { c("#c2dc9d") }
fn peach() -> Color { c("#e9b99a") }
fn label(value: impl Into<String>, size: f32, color: Color) -> El {
    text(value).font(TextStyle::new(size, 450.0)).color(color)
}
fn heading(value: impl Into<String>, size: f32) -> El {
    text(value).font(TextStyle::new(size, 550.0).tracking(-0.6)).color(ink())
}
fn hebrew(value: impl Into<String>, size: f32) -> El {
    text(value).font(TextStyle::new(size, 400.0).family(Family::Named("Arial Hebrew, Arial"))
        .lh(size * 1.8)).color(ink()).align(Align::Start).wrap().w_full()
}
fn button(key: &str, value: impl Into<String>, primary: bool, action: impl Fn(&mut State) + 'static) -> El {
    let value = value.into();
    row().key(key).role("button").label(value.clone()).focusable(true).cursor(Cursor::Pointer)
        .center().px(18.0).py(12.0).radius(10.0).gap(8.0)
        .fill(if primary { green() } else { panel() }).border(1.0, if primary { green() } else { line() })
        .hover(Color::WHITE.alpha(0.07)).focus_ring(2.0, 3.0, green())
        .on_press(action).child(label(value, 13.0, if primary { bg() } else { ink() }))
}
fn small(key: &str, value: impl Into<String>, active: bool, action: impl Fn(&mut State) + 'static) -> El {
    let value = value.into();
    row().key(key).role("button").label(value.clone()).focusable(true).cursor(Cursor::Pointer)
        .px(12.0).py(8.0).radius(8.0).fill(if active { c("#344332") } else { Color::TRANSPARENT })
        .hover(Color::WHITE.alpha(0.05)).focus_ring(1.0, 2.0, green()).on_press(action)
        .child(label(value, 12.0, if active { green() } else { muted() }))
}
fn pill(value: impl Into<String>, color: Color) -> El {
    row().px(10.0).py(5.0).radius(20.0).fill(color.alpha(0.10)).child(label(value, 11.0, color))
}
fn scroll(key: &str, content: El) -> El {
    col().key(key).grow(1.0).min_h(0.0).w_full().scroll(ScrollSpec { stick_bottom: false })
        .child(content.w_full())
}
fn level_name(level: &str) -> &str {
    match level { "gimel" => "Ulpan Gimel", "dalet" => "Ulpan Dalet", "hei" => "Ulpan Hei", "vav" => "Ulpan Vav", _ => "All levels" }
}
fn topic_name(topic: &str) -> &str {
    TOPICS.iter().find(|(id, _)| *id == topic).map(|(_, name)| *name).unwrap_or(topic)
}
pub fn interval(seconds: i64) -> String {
    if seconds < 3600 { format!("{}m", (seconds / 60).max(1)) }
    else if seconds < 86400 { format!("{}h", seconds / 3600) }
    else { format!("{}d", seconds / 86400) }
}

pub fn view(s: &State, _: &mut Cx<State>) -> El {
    if s.ambient_review {
        return col().w_full().h_full().fill(bg()).pt(34.0)
            .child(row().px(32.0).justify_between().center_y()
                .child(label("א   IVRIT  /  A MOMENT OF RECALL",11.0,green()))
                .child(small("ambient-dismiss","Not now",false,|s| {
                    s.end_focus(); s.pause(30); s.page = Page::Home;
                    if !s.headless { crate::platform::hide_main(); }
                })))
            .child(if s.page == Page::Complete { complete(s) } else { review(s) });
    }
    let mut root = col().key("app").w_full().h_full().fill(bg()).pt(34.0);
    let brand = row().center_y().gap(10.0)
        .child(el().size(34.0, 34.0).center().radius(10.0).fill(green()).child(label("א", 25.0, bg())))
        .child(heading("ivrit", 23.0)).child(label("/  Hebrew, in context", 12.0, muted()));
    let mut nav = row().center_y().gap(5.0);
    for (key, name, page) in [("home", "Discover", Page::Home), ("words", "My words", Page::Words),
        ("decks", "Deck library", Page::Decks), ("sessions", "My rhythm", Page::Sessions)] {
        nav = nav.child(small(key, name, s.page == page, move |s| s.navigate(page)));
    }
    root = root.child(row().px(36.0).pb(24.0).center_y().justify_between().child(brand).child(nav));
    root = root.child(el().h(1.0).w_full().fill(line()));
    if s.focused {
        let remaining = (s.focus_end.unwrap_or(s.now) - s.now).max(0);
        root = root.child(row().px(38.0).py(10.0).center_y().justify_between().fill(c("#263126"))
            .child(label(format!("FOCUS SESSION  ·  {:02}:{:02} remaining", remaining / 60, remaining % 60), 11.0, green()))
            .child(small("end-focus", "End focus  ↗", false, |s| { s.end_focus(); s.page = Page::Home; })));
    }
    if !s.error.is_empty() {
        root = root.child(row().px(36.0).py(10.0).gap(16.0)
            .child(label(&s.error, 12.0, peach()).wrap().grow(1.0))
            .child(small("dismiss-error", "Dismiss", false, |s| s.error.clear())));
    }
    let content = match s.page {
        Page::Home => home(s), Page::Reader => reader(s), Page::Review => review(s),
        Page::Sessions => sessions(s), Page::Words => words(s), Page::Decks => decks(s), Page::Complete => complete(s),
    };
    root = root.child(content);
    let status = if !s.reminders_enabled { "Reminders off · set your rhythm".to_string() }
        else if s.reminders.quiet_until > s.now { format!("Quiet time · {} left", interval(s.reminders.quiet_until - s.now)) }
        else { "Gentle reminders on".into() };
    root.child(row().h(42.0).px(36.0).center_y().justify_between().border_sides([1.0,0.0,0.0,0.0], line())
        .child(label(if s.message.is_empty() { "LOCAL FIRST   /   Your words stay on your Mac" } else { &s.message }, 11.0, muted()).truncate().grow(1.0))
        .child(small("status", status, false, |s| s.navigate(Page::Sessions))))
}

fn home(s: &State) -> El {
    let hero = col().grow(1.0).gap(14.0)
        .child(label("SMALL SESSIONS. A BIGGER WORLD.", 10.0, green()))
        .child(heading("A little Hebrew.\nA little more life.", 43.0))
        .child(label("Read something real. Collect the unfamiliar.\nLet the words find their way into your day.", 14.0, muted()).wrap())
        .child(row().gap(10.0).pt(10.0)
            .child(button("start-reading", "Start a focused read   ↗", true, |s| s.start_reading()))
            .child(button("start-review", format!("Review  ·  {} due", s.stats.due), false, |s| s.start_review(true))));
    let rhythm = col().w(270.0).padding(24.0).radius(16.0).fill(panel()).border(1.0, line()).gap(20.0)
        .child(row().justify_between().center_y().child(label("YOUR DAILY RHYTHM", 10.0, muted())).child(label("◷", 20.0, green())))
        .child(heading(s.sessions.first().map(|v| format!("{:02}:{:02}",v.hour,v.minute)).unwrap_or_else(|| "Your time".into()), 34.0))
        .child(label(s.sessions.first().map(|v| format!("{} minutes, just for Hebrew", v.duration_minutes)).unwrap_or_else(|| "Make a little room for learning".into()), 12.0, muted()))
        .child(el().h(1.0).w_full().fill(line()))
        .child(row().gap(30.0)
            .child(col().gap(6.0).child(heading(s.stats.marked.to_string(), 23.0)).child(label("words collected", 10.0, muted())))
            .child(col().gap(6.0).child(heading(s.read.len().to_string(), 23.0)).child(label("stories read", 10.0, muted()))))
        .child(small("edit-rhythm", "Make it a habit   →", false, |s| s.navigate(Page::Sessions)));
    let mut levels = row().flex_wrap().gap(3.0);
    for level in ["gimel", "dalet", "hei", "vav", "all"] {
        levels = levels.child(small(&format!("level-{level}"), level_name(level), s.level == level, move |s| s.set_level(level)));
    }
    let mut topics = row().flex_wrap().gap(3.0);
    for &(id, name) in TOPICS {
        topics = topics.child(small(&format!("topic-{id}"), name, s.topic == id, move |s| s.topic = id.into()));
    }
    let mut stories = col().gap(10.0);
    for i in s.filtered_stories() {
        let story = &s.stories[i];
        stories = stories.child(row().key(format!("story-{i}")).padding(19.0).radius(12.0)
            .fill(panel()).border(1.0, line()).gap(24.0).center_y().cursor(Cursor::Pointer)
            .role("button").label(format!("Read {}", story.title)).focusable(true)
            .hover(green().alpha(0.045)).on_press(move |s: &mut State| s.open_story(i))
            .child(col().w(122.0).gap(10.0).child(pill(topic_name(&story.topic), peach()))
                .child(label(format!("{} min read",story.estimated_minutes), 11.0, muted())))
            .child(col().grow(1.0).min_w(0.0).gap(4.0)
                .child(hebrew(&story.title, 23.0)).child(hebrew(&story.summary, 13.0).color(muted())))
            .child(label(if s.read.contains(&story.id) { "✓" } else { "↗" }, 22.0, green())));
    }
    if s.filtered_stories().is_empty() { stories = stories.child(label("No stories at this level and topic yet. Try another filter.", 14.0, muted())); }
    scroll("discover-scroll", col().padding(36.0).gap(26.0)
        .child(row().gap(42.0).child(hero).child(rhythm))
        .child(col().pt(12.0).gap(12.0).child(heading("Stories for the life you live", 21.0)).child(levels))
        .child(topics).child(stories))
}

fn reader(s: &State) -> El {
    let Some(story) = s.stories.get(s.story_index) else { return label("No stories installed.", 16.0, muted()); };
    let mut paragraphs = col().gap(25.0);
    for (i, paragraph) in story.paragraphs.iter().enumerate() {
        let context = paragraph.clone();
        let mut p = hebrew(paragraph, 25.0).key(format!("paragraph-{i}"));
        let mut spans = vec![];
        for (a,b) in crate::text::word_ranges(paragraph) {
            let word = &paragraph[a..b];
            p = p.link(Link::new(a..b, word).role("button").label(format!("Save {word} for later"))
                .hover(LinkPaint::new().bg(green().alpha(0.13)).color(green())));
            if s.selected.contains(word) {
                spans.push(Span { start: a as u32, end: b as u32, color: Some(green()), bg: Some(green().alpha(0.13)), ..Span::default() });
            }
        }
        p = p.spans(spans).on_link(move |s: &mut State, word, _| s.mark(word, &context));
        paragraphs = paragraphs.child(p);
    }
    let top = row().justify_between().center_y()
        .child(small("reader-back", "←  All stories", false, |s| s.page = Page::Home))
        .child(row().gap(10.0).child(pill(level_name(&story.level), green())).child(pill(topic_name(&story.topic), peach())));
    let article = col().max_w(790.0).w_full().self_center().gap(24.0)
        .child(top).child(hebrew(&story.title, 39.0))
        .child(row().justify_between().center_y().pb(16.0).border_sides([0.0,0.0,1.0,0.0], line())
            .child(label("Click any unfamiliar word. Stay with the story.", 12.0, muted()))
            .child(pill(format!("{} collected", s.selected.len()), green())))
        .child(paragraphs)
        .child(row().pt(22.0).gap(12.0).justify_between()
            .child(button("finish-story", "Finish story   ✓", true, |s| s.finish_story()))
            .child(button("reader-review", "Review collected words   →", false, |s| s.start_review(true))));
    scroll("reader-scroll", col().padding(36.0).child(article))
}

fn review(s: &State) -> El {
    let Some(card) = s.queue.first() else {
        return col().grow(1.0).center().gap(20.0)
            .child(label("✓", 38.0, green())).child(heading("Room to breathe.", 34.0))
            .child(label("No words are due right now. Read a story and collect a few more.", 14.0, muted()))
            .child(button("empty-read", "Find a story   ↗", true, |s| { s.end_focus(); s.page = Page::Home; }));
    };
    let mut face = col().key("review-card").w_full().min_h(300.0).padding(32.0).radius(20.0)
        .fill(panel()).border(1.0, line()).center().gap(18.0)
        .child(label(if s.revealed { "MAKE THE MEANING YOUR OWN" } else { "A WORD YOU MET IN THE WORLD" }, 10.0, green()))
        .child(hebrew(if s.revealed { card.presentation.as_ref().map(|p|p.surface.as_str()).unwrap_or(&card.surface) }
            else { &card.surface }, 52.0).key("review-word").align(Align::Center));
    if s.revealed {
        if let Some(p) = &card.presentation {
            face = face.child(hebrew(&p.grammar.label(),16.0).key("review-grammar").color(muted()).align(Align::Center))
                .child(el().h(1.0).w(64.0).fill(line()))
                .child(hebrew(&p.definition, 24.0).key("review-definition").align(Align::Center))
                .child(hebrew(&p.example, 20.0).key("review-example").color(muted()).align(Align::Center));
        } else {
            let failed = s.words.iter().find(|w|crate::store::normalize_term(&w.surface)==crate::store::normalize_term(&card.surface))
                .is_some_and(|w|w.enrichment_status=="failed");
            face = face.child(label(if failed { "Preparation paused. Retry in My words." }
                else { "Preparing niqqud and Hebrew grammar… This card will update automatically." },14.0,muted()).wrap())
                .child(small("review-preparation-words","My words",false,|s|s.navigate(Page::Words)));
        }
    } else {
        face = face.role("button").label("Reveal Hebrew meaning").focusable(true).cursor(Cursor::Pointer)
            .on_press(|s: &mut State| s.revealed = true)
            .child(label("Think of its meaning. Click to turn the card.", 13.0, muted()));
    }
    let mut controls = row().gap(12.0).w_full();
    if s.revealed {
        for (i, (name, rating)) in [("Again",Rating::Again),("Hard",Rating::Hard),("Good",Rating::Good),("Easy",Rating::Easy)].into_iter().enumerate() {
            controls = controls.child(button(&format!("rate-{}",name.to_lowercase()), format!("{name}  ·  {}", interval(s.intervals[i])), i == 2,
                move |s| s.rate(rating)).disabled(card.presentation.is_none() || s.rating_pending()).grow(1.0));
        }
    } else {
        controls = controls.justify_center().child(button("reveal", "Reveal meaning   ↵", true, |s| s.revealed = true));
    }
    scroll("review-scroll", col().padding(42.0).gap(24.0).max_w(850.0).self_center()
        .child(row().justify_between().center_y().child(heading("Let it come back to you.", 28.0))
            .child(pill(format!("{} reviewed  ·  {} remaining",s.reviewed,s.queue.len()),green())))
        .child(face).child(controls)
        .child(label(if s.rating_pending() { "Saving your rating… Retrying automatically." }
            else if s.revealed { "1  Again     2  Hard     3  Good     4  Easy        /        Esc to leave focus" }
            else { "SPACE to reveal        /        No translation. Just understanding." }, 11.0, muted()).align(Align::Center).w_full())
        .child(small("review-pause", "Not now · pause for 30 minutes", false, |s| { s.end_focus(); s.pause(30); s.page = Page::Home; })))
}

fn complete(s: &State) -> El {
    col().grow(1.0).center().gap(22.0).padding(40.0)
        .child(pill("A LITTLE PROGRESS, EVERY DAY", green()))
        .child(heading("Take those words with you.", 37.0))
        .child(label(format!("{} cards reviewed. Your next reviews are scheduled automatically.",s.reviewed), 14.0, muted()))
        .child(row().gap(12.0).pt(12.0)
            .child(button("continue-study", "A little more   →", true, |s| { s.start_review(true); if s.queue.is_empty() { s.start_reading(); } }))
            .child(button("finish-session", "Done for now   ✓", false, |s| { s.end_focus(); s.page = Page::Home; if !s.headless { crate::platform::hide_main(); } })))
}

fn sessions(s: &State) -> El {
    let mut scheduled = col().gap(10.0);
    for session in &s.sessions {
        let id = session.id;
        scheduled = scheduled.child(row().padding(20.0).fill(panel()).radius(12.0).justify_between().center_y()
            .child(row().gap(22.0).center_y().child(heading(format!("{:02}:{:02}",session.hour,session.minute),27.0))
                .child(label(format!("Every day  ·  {} minutes",session.duration_minutes),13.0,muted())))
            .child(small(&format!("remove-session-{id}"),"Remove",false,move |s| { s.report(s.store.remove_session(id)); s.refresh(); })));
    }
    let editor = col().padding(24.0).radius(14.0).border(1.0,line()).gap(18.0)
        .child(heading("Make a little room.",20.0))
        .child(label("Choose a daily start time and a focused session length.",13.0,muted()))
        .child(row().gap(10.0).center_y()
            .child(small("hour-minus","−",false,|s| s.new_hour = (s.new_hour+23)%24))
            .child(heading(format!("{:02}",s.new_hour),25.0))
            .child(small("hour-plus","+",false,|s| s.new_hour = (s.new_hour+1)%24))
            .child(label(":",24.0,muted()))
            .child(small("minute-minus","−",false,|s| s.new_minute = (s.new_minute+55)%60))
            .child(heading(format!("{:02}",s.new_minute),25.0))
            .child(small("minute-plus","+",false,|s| s.new_minute = (s.new_minute+5)%60))
            .child(label("  for",13.0,muted()))
            .child(small("duration-minus","−",false,|s| s.session_minutes = s.session_minutes.saturating_sub(5).max(5)))
            .child(label(format!("{} min",s.session_minutes),15.0,ink()))
            .child(small("duration-plus","+",false,|s| s.session_minutes = (s.session_minutes+5).min(120)))
            .child(button("add-session","Add daily session",true,|s| s.add_session())));
    let mut pause = row().gap(8.0).flex_wrap();
    for (minutes,title) in [(30,"30 minutes"),(60,"1 hour"),(90,"1½ hours"),(120,"2 hours")] {
        pause = pause.child(button(&format!("pause-{minutes}"),title,false,move |s| s.pause(minutes)));
    }
    pause = pause.child(small("resume","Resume now",false,|s| s.resume()));
    scroll("sessions-scroll",col().padding(36.0).gap(24.0)
        .child(heading("Your rhythm, your rules.",32.0))
        .child(label("A focused read in the morning. Small moments of recall throughout the day.",14.0,muted()))
        .child(row().padding(20.0).fill(c("#263126")).radius(12.0).justify_between().center_y()
            .child(col().gap(8.0).child(heading("Background reminders",18.0))
                .child(label("A notification first. A focus card one minute later. Keep Ivrit running.",12.0,muted())))
            .child(button("toggle-reminders",if s.reminders_enabled { "Turn off" } else { "Enable reminders" },!s.reminders_enabled,|s| s.toggle_reminders())))
        .child(scheduled).child(editor).child(heading("Need some uninterrupted time?",20.0)).child(pause)
        .child(label("Times use your Mac’s local timezone. Pausing stops both review interruptions and scheduled focus sessions.\nMissed reviews remain due; they are never marked as learned. Esc always leaves focus mode.",12.0,muted()).wrap()))
}

fn words(s: &State) -> El {
    if let Some(surface) = &s.editor_surface {
        let style = TextStyle::new(20.0,400.0).family(Family::Named("Arial Hebrew, Arial")).lh(32.0);
        let input = |key: &str, edit: &rune::TextEdit, placeholder: &str| {
            rune::text_input(edit,style).key(key).w_full().min_h(60.0).padding(16.0).radius(10.0)
                .fill(panel()).border(1.0,line()).color(ink()).align(Align::Start)
                .placeholder(placeholder,muted())
        };
        return scroll("definition-scroll",col().padding(38.0).gap(24.0)
            .child(row().gap(12.0)
                .child(button("editor-back","← My words",false,|s| s.editor_surface = None))
                .child(button("editor-review",format!("Review {} due",s.stats.due),true,|s| s.start_review(true))))
            .child(heading("Correct this word’s meaning.",30.0))
            .child(hebrew(surface,38.0))
            .child(label("Optional corrections. Missing meanings are prepared automatically in the background.",14.0,muted()).wrap())
            .child(input("definition-input",&s.editor_definition,"הסבר פשוט בעברית").on_edit(|s: &mut State| &mut s.editor_definition))
            .child(input("example-input",&s.editor_example,"משפט קצר לדוגמה").on_edit(|s: &mut State| &mut s.editor_example))
            .child(row().gap(12.0).child(button("save-definition","Save meaning",true,|s| s.save_word()))
                .child(button("cancel-definition","Cancel",false,|s| s.editor_surface = None))));
    }
    let mut list = col().gap(10.0);
    for (i,word) in s.words.iter().enumerate() {
        let mut entry = row().key(format!("saved-word-{i}")).padding(20.0).radius(12.0).fill(panel()).gap(20.0).center_y()
            .child(pill(match word.enrichment_status.as_str() {
                "failed" => "Preparation paused", "running" => "Preparing Hebrew + niqqud…",
                "pending" => "Waiting to prepare…", _ if word.ready => "Ready to review", _ => "Waiting to prepare…"
            },if word.ready { green() } else { peach() }))
            .child(hebrew(&word.context,15.0).color(muted()).grow(1.0).max_h(90.0))
            .child(hebrew(&word.surface,24.0).w(160.0));
        if word.enrichment_status == "failed" {
            let surface = word.surface.clone();
            entry = entry.child(small(&format!("retry-{i}"),"Retry",false,move |s| s.retry_word(&surface)));
        }
        let surface = word.surface.clone();
        entry = entry.child(small(&format!("enrich-{i}"),"Edit",false,move |s| s.edit_word(&surface)));
        list = list.child(entry);
        if !word.enrichment_error.is_empty() {
            list = list.child(label(&word.enrichment_error,12.0,peach()).wrap());
        }
    }
    if s.words.is_empty() { list = list.child(label("Your collection starts with a click. Open a story and mark a word you want to remember.",15.0,muted()).wrap()); }
    scroll("words-scroll",col().padding(36.0).gap(24.0)
        .child(row().justify_between().center_y().child(heading("Words worth keeping.",32.0))
            .child(button("words-review",format!("Review {} due",s.stats.due),true,|s| s.start_review(true))))
        .child(label(format!("{} collected  /  {} established  /  {} awaiting a learner-friendly definition",s.stats.marked,s.stats.learned,s.stats.pending),13.0,muted()))
        .child(label("Missing definitions and examples are prepared once with your OpenCode login, then saved for offline study. Dictionary: Hebrew WordNet (Ordan & Wintner, 2007).",13.0,muted()).wrap())
        .child(list))
}

fn decks(s: &State) -> El {
    if let Some(id) = &s.selected_deck {
        let name = s.decks.iter().find(|d| &d.id == id).map(|d| d.name.as_str()).unwrap_or("Deck vocabulary");
        let search = rune::text_input(&s.deck_query,TextStyle::new(18.0,400.0))
            .key("deck-search-input").grow(1.0).padding(12.0).radius(10.0).fill(panel()).color(ink())
            .placeholder("Search Hebrew vocabulary",muted()).on_edit(|s: &mut State| &mut s.deck_query);
        let mut entries = col().gap(10.0);
        for (i, word) in s.deck_words.iter().take(30).enumerate() {
            entries = entries.child(row().padding(16.0).radius(12.0).fill(panel()).gap(18.0).center_y()
                .child(button(&format!("collect-deck-{i}"),if word.collected { "Collected ✓" } else { "Collect word" },false,
                    move |s| s.collect_deck_word(i)).disabled(word.collected))
                .child(pill(if word.ready { "Hebrew meaning ready" } else { "Needs Hebrew meaning" },if word.ready { green() } else { peach() }))
                .child(hebrew(&word.surface,23.0).grow(1.0)));
        }
        if s.deck_words.is_empty() { entries = entries.child(label("No matching vocabulary in this deck.",14.0,muted())); }
        return scroll("deck-vocabulary",col().padding(36.0).gap(20.0)
            .child(small("back-decks","←  All decks",false,|s| s.selected_deck = None))
            .child(heading(name,28.0))
            .child(label("Collect the words you want to learn. Missing Hebrew meanings are prepared automatically.",13.0,muted()).wrap())
            .child(row().gap(12.0).child(search).child(button("search-deck","Search",true,|s| s.load_deck_words(0))))
            .child(entries)
            .child(row().justify_between().center_y()
                .child(button("deck-previous","← Previous",false,|s| s.load_deck_words(s.deck_offset.saturating_sub(30))).disabled(s.deck_offset == 0))
                .child(label(format!("Page {}",s.deck_offset / 30 + 1),13.0,muted()))
                .child(button("deck-next","Next →",false,|s| s.load_deck_words(s.deck_offset + 30)).disabled(s.deck_words.len() <= 30))));
    }
    let mut list = col().gap(12.0);
    for (i,deck) in s.decks.iter().enumerate() {
        if deck.note_count == 0 { continue; }
        let id = deck.id.clone();
        list = list.child(col().key(format!("deck-{i}")).padding(22.0).gap(10.0).radius(12.0).fill(panel())
            .child(heading(&deck.name,20.0)).child(label(format!("{} notes  ·  Original note fields preserved",deck.note_count),12.0,green()))
            .child(row().justify_between().center_y().child(label(&deck.source,11.0,muted()).wrap())
                .child(button(&format!("browse-deck-{i}"),"Browse vocabulary →",false,move |s| s.browse_deck(&id)))));
    }
    if s.decks.is_empty() { list = list.child(label("No imported Anki decks yet. Use the importer below to add downloaded .apkg files.",14.0,muted()).wrap()); }
    scroll("decks-scroll",col().padding(36.0).gap(24.0)
        .child(heading("A foundation for every new word.",32.0))
        .child(label("Choose vocabulary from your Anki decks to build a personal baseline.\nOnly collected words with Hebrew learner definitions enter your review queue.",14.0,muted()).wrap())
        .child(list)
        .child(col().padding(22.0).radius(12.0).border(1.0,line()).gap(12.0)
            .child(heading("Import a deck",18.0))
            .child(label("Choose one or more Anki packages. Import runs in the background and preserves the original notes.",12.0,muted()).wrap())
            .child(row().gap(12.0)
                .child(button("import-decks",if s.importing { "Importing…" } else if s.choosing_decks { "Choosing files…" } else { "Choose .apkg files…" },true,|s| s.import_decks()).disabled(s.importing || s.choosing_decks))
                .child(button("refresh-decks","Refresh library",false,|s| s.refresh()))))
        .child(label("Ulpan levels are pedagogical estimates, not official certification. Source decks and research are documented in research/anki-decks.md.",12.0,muted()).wrap()))
}
