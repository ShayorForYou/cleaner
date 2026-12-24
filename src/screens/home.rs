//! The first screen: what can go, what is worth doing, how the week went, and the way to everything else.

use crate::app::{App, Page};
use crate::engine::index::Shelf;
use crate::engine::suggest::{Do, Suggestion};
use crate::gfx::*;
use crate::ui::kit::*;
use crate::ui::theme::*;
use crate::ui::*;

/// Heights that everything needs at least; a smaller window scrolls.
const TALL: f32 = 624.0;

pub fn draw(app: &mut App, ui: &mut Ui, a: Rect) {
    let narrow = a.w < 860.0;
    let (cards, tools_h) = (338.0 + 40.0 + 104.0 + 40.0 + 132.0 + 8.0, 5.0 * 112.0 + 4.0 * 12.0);
    let content = if narrow { cards + 24.0 + tools_h } else { TALL.max(a.h) };
    if content <= a.h {
        return cards_and_tools(app, ui, a, false);
    }
    let view = rect(a.x - 24.0, a.y - 2.0, a.w + 48.0, a.h + 26.0);
    app.scrolled(ui, Page::Home.key(), view, content + 28.0, |app, ui, dy| {
        cards_and_tools(app, ui, rect(a.x, a.y + dy, a.w, if narrow { cards } else { content }), narrow);
        if narrow {
            tools(app, ui, rect(a.x, a.y + dy + cards + 24.0, a.w, tools_h));
        }
    });
}

fn cards_and_tools(app: &mut App, ui: &mut Ui, a: Rect, narrow: bool) {
    let gap = 20.0;
    let w = if narrow { a.w } else { ((a.w - gap) / 2.0).floor() };
    let spare = (a.h - 624.0).max(0.0);
    let hero_rect = rect(a.x, a.y + 4.0, w, 338.0 + (spare * 0.35).min(90.0));
    let card = rect(a.x, hero_rect.bottom() + 40.0, w, 104.0);
    let week = rect(a.x, card.bottom() + 40.0, w, a.bottom() - card.bottom() - 40.0);
    ui.enter(0, 26.0, |ui| hero(app, ui, hero_rect));
    ui.enter(2, 26.0, |ui| suggestions(app, ui, card));
    if week.h > 60.0 {
        ui.enter(4, 26.0, |ui| activity(app, ui, week));
    }
    if !narrow {
        tools(app, ui, rect(a.x + w + gap, a.y + 4.0, a.w - w - gap, a.h - 4.0));
    }
}

fn hero(app: &mut App, ui: &mut Ui, r: Rect) {
    let c = ui.c();
    let m = &app.model;
    let (busy, ready) = (m.busy(), m.safe_bytes());
    let known = m.items.is_some();
    ui.glass(r, radius::PANEL, 1.0);
    ui.traced(id("hero light", 0), r, radius::PANEL, busy);
    ui.mark(id("mark", 0), rect(r.x + 20.0, r.y + 20.0, 44.0, 44.0), busy);
    let k = id("scan", 0);
    if ui.icon_button(k, rect(r.right() - 64.0, r.y + 20.0, 44.0, 44.0), icons::RESTORE, "Look again") {
        app.model.scan(true);
    }
    let m = &app.model;
    let full = 1.0 - m.free_part();
    let cx = r.cx();
    // The block in the middle sits a little higher than the exact centre.
    let y = r.y + (r.h - 338.0) * 0.4;
    ui.accent_chip(id("full", 0), cx, y + 30.0, &if busy { "Looking around".to_string() } else { format!("{:.0}% full", full * 100.0) });
    ui.rolling_label(id("hero label", 0), if known && ready == 0 { if m.tasks.removing() { "Being cleaned" } else { "Nothing left to clean" } } else { "Can go right now" }, BODY, rect(r.x, y + 68.0, r.w, 22.0), Align::Center, c.muted);
    ui.rolling_bytes(id("hero size", 0), ready, HERO, LARGE, cx, y + 88.0);
    let note = if m.indexing() {
        format!("{} files seen", number(m.seen() as u64))
    } else if known && ready == 0 && m.tasks.removing() {
        "In the background".into()
    } else if known {
        format!("{}  ·  nothing of yours", count(m.items.iter().flatten().enumerate().filter(|(n, i)| i.group.safe() && m.open(*n)).count(), "place"))
    } else {
        "One moment".into()
    };
    ui.p.label(&note, META, rect(r.x, y + 166.0, r.w, 18.0), Align::Center, c.muted);
    ui.ticks(id("fill", 0), rect(r.x + 44.0, y + 196.0, r.w - 88.0, 30.0), full);
    let bw = 220.0;
    let quiet = 104.0;
    let x = cx - (bw + quiet + 10.0) / 2.0;
    let (can, text) = (known && ready > 0, if known && ready > 0 { format!("Clean {}", size(ready)) } else { "Clean".into() });
    if ui.main_button(id("clean now", 0), rect(x, y + 244.0, bw, 50.0), &text, Some(icons::SPARKLE), false, can) {
        app.model.pick_safe();
        app.clean(ui);
        return;
    }
    if ui.main_button(id("review", 0), rect(x + bw + 10.0, y + 244.0, quiet, 50.0), "Review", None, true, true) {
        app.go(ui, Page::Clean);
        return;
    }
    if let Some(d) = app.model.system_drive() {
        ui.pill(cx, r.bottom(), "Free space", &format!("{} of {}", size(d.free), size(d.total)));
    }
}

fn icon_of(d: Do) -> &'static str {
    match d {
        Do::Clean | Do::AutoClean => icons::SPARKLE,
        Do::Open(s) => Page::Files(s).icon(),
        Do::Twins => icons::TWINS,
        Do::Startup => icons::ROCKET,
        Do::EmptyBin => icons::TRASH,
        Do::Storage => icons::DISK,
    }
}

/// A small pile of cards. The one on top can be followed or put off, and then the next one comes up.
fn suggestions(app: &mut App, ui: &mut Ui, r: Rect) {
    let c = ui.c();
    let list = app.model.suggestions.clone();
    let n = list.len();
    let slot = |depth: f32| rect(r.x + 14.0 * depth, r.y + 9.0 * depth, r.w - 28.0 * depth, r.h);
    for (i, s) in list.iter().enumerate().take(3).rev() {
        let depth = ui.spring_from(id(s.key, 0xCA4D), i as f32 + 1.0, i as f32, SOFT);
        let q = slot(depth.max(0.0));
        let seen = (3.0 - depth).clamp(0.0, 1.0) * if i == 0 { 1.0 } else { 0.75 };
        ui.faded(seen, |ui| {
            // The cards below would show through the glass, so the ones on top get a body.
            if i < n.min(3) - 1 {
                ui.p.slab(q, radius::CARD, fade(c.sheet(), if ui.dark { 0.9 } else { 0.72 }));
            }
            ui.glass(q, radius::CARD, 1.0);
        });
        if i == 0 {
            card(app, ui, q, s, (1.0 - depth).clamp(0.0, 1.0), true);
        }
    }
    if n == 0 {
        ui.glass(r, radius::CARD, 1.0);
        ui.icon_tile_now(icons::CHECK, rect(r.x + 20.0, r.cy() - 22.0, 44.0, 44.0));
        ui.row_text(r, 80.0, &Row { title: "Nothing to do", note: if app.model.busy() { "Still looking around" } else { "This PC is tidy" }, ..Default::default() });
    }
    if let Some((s, since)) = app.leaving.clone() {
        let t = (ui.now - since) as f32 / 0.34;
        if t >= 1.0 || ui.calm {
            app.leaving = None;
        } else {
            ui.animating = true;
            let e = out(t);
            let live = std::mem::replace(&mut ui.live, false);
            let st = ui.p.state();
            ui.p.shift(-90.0 * e, 0.0);
            ui.p.turn(-0.05 * e, r.cx(), r.bottom());
            ui.faded(1.0 - t, |ui| {
                ui.p.slab(r, radius::CARD, fade(c.sheet(), 0.72));
                ui.glass(r, radius::CARD, 1.0);
                card(app, ui, r, &s, 1.0, false);
            });
            ui.p.restore(st);
            ui.live = live;
        }
    }
    ui.pill(r.cx(), r.y, "Worth doing", &if n > 1 { n.to_string() } else { String::new() });
}

fn card(app: &mut App, ui: &mut Ui, r: Rect, s: &Suggestion, a: f32, live: bool) {
    ui.faded(a, |ui| {
        let cy = r.cy() + 6.0;
        ui.icon_tile_now(icon_of(s.act), rect(r.x + 20.0, cy - 22.0, 44.0, 44.0));
        let (gw, lw) = (ui.small_width(s.button), ui.small_width("Later"));
        let right = r.right() - 18.0;
        ui.row_text(rect(r.x, cy - 32.0, r.w, 64.0), 80.0, &Row { title: &s.title, note: &s.note, trailing: gw + lw + 20.0, ..Default::default() });
        let go = ui.small_button(id("sug go", 0), right - gw, cy, s.button, true).0;
        let later = ui.small_button(id("sug later", 0), right - gw - 8.0 - lw, cy, "Later", false).0;
        if !live {
            return;
        }
        if later {
            app.leaving = Some((s.clone(), ui.now));
            app.model.put_off(s.key);
        }
        if go {
            app.follow(ui, s.act);
        }
    });
}

fn activity(app: &mut App, ui: &mut Ui, r: Rect) {
    let c = ui.c();
    let p = ui.glass_button(id("week", 0), r, radius::CARD, 1.0, 0.985);
    let b = app.model.buckets(0);
    let sum = |f: fn(&charts::Bucket) -> u64| b.iter().map(f).sum::<u64>();
    let left = 168.0;
    let mid = r.cy() + 6.0;
    for (i, (v, what, col)) in [(sum(|b| b.freed), "freed", c.accent_line), (sum(|b| b.added), "new", c.second)].into_iter().enumerate() {
        let y = mid - 13.0 + 26.0 * i as f32;
        ui.p.dot(r.x + 26.0, y, 3.5, col);
        ui.p.label(&format!("{} {what}", size(v)), BODY, rect(r.x + 40.0, y - 11.0, left - 40.0, 22.0), Align::Left, c.ink);
    }
    ui.mini_trend(id("week line", 0), rect(r.x + left, r.y + 24.0, r.w - left - 22.0, r.h - 42.0), &b);
    let hit = ui.release(p);
    ui.pill(r.cx(), r.y, "This week", "");
    if hit {
        app.go(ui, Page::History);
    }
}

fn tools(app: &mut App, ui: &mut Ui, r: Rect) {
    let m = &app.model;
    let shelf = |s: Shelf| app.sums.get(&s).map(|(n, b)| (if *n > 0 { size(*b) } else { "None".into() }, s.note().to_string()));
    let wait = || ("".to_string(), if m.indexing() { "Looking".to_string() } else { "".into() });
    let on = m.startup.iter().flatten().filter(|s| s.on).count();
    let free = m.system_drive().map_or(String::new(), |d| format!("{} free", size(d.free)));
    let all: [(Page, (String, String)); 10] = [
        (Page::Clean, (if m.items.is_some() { size(m.items.iter().flatten().enumerate().filter(|(n, _)| m.open(*n)).map(|(_, i)| i.size).sum()) } else { String::new() }, "Choose what goes".into())),
        (Page::Storage, (free, "What takes the room".into())),
        (Page::Files(Shelf::Large), shelf(Shelf::Large).unwrap_or_else(wait)),
        (Page::Twins, (m.twins.as_ref().map_or(String::new(), |t| if t.is_empty() { "None".into() } else { size(t.iter().map(|s| s.spare()).sum()) }), "Exactly the same twice".into())),
        (Page::Files(Shelf::Downloads), shelf(Shelf::Downloads).unwrap_or_else(wait)),
        (Page::Files(Shelf::Screenshots), shelf(Shelf::Screenshots).unwrap_or_else(wait)),
        (Page::Files(Shelf::Installers), shelf(Shelf::Installers).unwrap_or_else(wait)),
        (Page::Apps, (String::new(), "Remove what you never open".into())),
        (Page::Startup, (if m.startup.is_some() { format!("{on} on") } else { String::new() }, "What opens with Windows".into())),
        (Page::System, (String::new(), "Memory, processor, open apps".into())),
    ];
    let gap = 12.0;
    let (cw, ch) = (((r.w - gap) / 2.0).floor(), ((r.h - 4.0 * gap) / 5.0).min(150.0));
    let c = ui.c();
    let mut hit = None;
    for (i, (page, (value, note))) in all.into_iter().enumerate() {
        let q = rect(r.x + (i % 2) as f32 * (cw + gap), r.y + (i / 2) as f32 * (ch + gap), cw, ch);
        let k = id("tool", i);
        ui.enter(1 + i, 26.0, |ui| {
            let p = ui.press(k, q, radius::CARD, 0.97);
            ui.glass(q, radius::CARD, 1.0);
            ui.spot(&p, q, radius::CARD);
            ui.rolling_label(k ^ 5, &value, BODY, rect(q.x + 66.0, q.y + 14.0, cw - 84.0, 44.0), Align::Right, c.ink);
            ui.p.label(page.title(), TITLE, rect(q.x + 18.0, q.bottom() - 47.0, cw - 36.0, 20.0), Align::Left, c.ink);
            ui.p.label(&note, META, rect(q.x + 18.0, q.bottom() - 27.0, cw - 36.0, 16.0), Align::Left, c.muted);
            if ui.release(p) {
                hit = Some(page);
            }
        });
        // Outside of the entrance, because it may be flying in at this moment.
        ui.enter(1 + i, 26.0, |ui| ui.icon_tile(page.icon(), rect(q.x + 14.0, q.y + 14.0, 44.0, 44.0), page.key()));
    }
    if let Some(p) = hit {
        app.go(ui, p);
    }
}
