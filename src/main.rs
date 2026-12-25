mod draw;
mod load;
mod vm;

use crossterm::{cursor, event::*, execute, queue, style::*, terminal};
use std::{io::{stdin, stdout, Write}, time::{Duration, Instant}};

const RAMP: &[u8] = b" .:-=+*#%@";

fn glyph(r: u8, g: u8, b: u8) -> char {
    let l = (r as u32 * 30 + g as u32 * 59 + b as u32 * 11) / 100;
    RAMP[l as usize * (RAMP.len() - 1) / 255] as char
}

/// Stage size in characters (cells are about twice as tall as wide) and its offset.
fn layout() -> (u32, u32, u16, u16) {
    let (tw, th) = terminal::size().unwrap_or((80, 24));
    let w = (tw as u32).min(th as u32 * 8 / 3).max(8);
    let h = (w * 3 / 8).max(3);
    (w, h, (tw as u32).saturating_sub(w) as u16 / 2, (th as u32).saturating_sub(h) as u16 / 2)
}

fn key_name(k: KeyCode) -> Option<String> {
    Some(match k {
        KeyCode::Char(' ') => "space".into(),
        KeyCode::Char(c) => c.to_lowercase().to_string(),
        KeyCode::Up => "up arrow".into(), KeyCode::Down => "down arrow".into(),
        KeyCode::Left => "left arrow".into(), KeyCode::Right => "right arrow".into(),
        KeyCode::Enter => "enter".into(),
        _ => return None,
    })
}

fn run(e: &mut vm::Engine) -> std::io::Result<()> {
    let mut out = stdout();
    let mut old = (0, 0, 0, 0);
    loop {
        let frame = Instant::now();
        let view @ (w, h, ox, oy) = layout();
        while poll(Duration::ZERO)? {
            match read()? {
                Event::Key(k) => {
                    if k.code == KeyCode::Esc || (k.code == KeyCode::Char('c') && k.modifiers.contains(KeyModifiers::CONTROL)) { return Ok(()); }
                    let Some(name) = key_name(k.code) else { continue };
                    if k.kind == KeyEventKind::Release { e.keys.remove(&name); continue; }
                    // Most Linux terminals never report releases, so keys expire.
                    let hold = if cfg!(windows) { 3_600_000 } else { 500 };
                    e.keys.insert(name.clone(), Instant::now() + Duration::from_millis(hold));
                    e.fire("event_whenkeypressed", &name, None);
                }
                Event::Mouse(m) => {
                    e.mouse.0 = ((m.column as f64 - ox as f64 + 0.5) / w as f64 * 480.0 - 240.0).clamp(-240.0, 240.0);
                    e.mouse.1 = (180.0 - (m.row as f64 - oy as f64 + 0.5) / h as f64 * 360.0).clamp(-180.0, 180.0);
                    match m.kind {
                        MouseEventKind::Down(_) => {
                            e.mouse.2 = true;
                            let hit = (1..e.sprites.len()).rev().find(|&s| e.touching(s, "_mouse_"));
                            let (uid, op) = match hit { Some(s) => (e.sprites[s].uid, "event_whenthisspriteclicked"), None => (e.sprites[0].uid, "event_whenstageclicked") };
                            e.fire(op, "", Some(uid));
                        }
                        MouseEventKind::Up(_) => e.mouse.2 = false,
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        let now = Instant::now();
        e.keys.retain(|_, until| *until > now);
        e.tick();
        let pix = e.render(w, h);
        if view != old { queue!(out, ResetColor, terminal::Clear(terminal::ClearType::All))?; old = view; }
        let mut last = None;
        for (i, p) in pix.pixels().iter().enumerate() {
            let (x, y) = (i as u32 % w, i as u32 / w);
            if x == 0 { queue!(out, cursor::MoveTo(ox, oy + y as u16))?; }
            let rgb = (p.red(), p.green(), p.blue());
            if last != Some(rgb) { queue!(out, SetForegroundColor(Color::Rgb { r: rgb.0, g: rgb.1, b: rgb.2 }))?; last = Some(rgb); }
            queue!(out, Print(glyph(rgb.0, rgb.1, rgb.2)))?;
        }
        out.flush()?;
        std::thread::sleep(Duration::from_millis(33).saturating_sub(frame.elapsed()));
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| {
        println!("ASCIICat - drag a .sb3 file here (or type its path), then press Enter:");
        let mut s = String::new();
        stdin().read_line(&mut s).ok();
        s.trim().trim_matches(|c| c == '"' || c == '\'').into()
    });
    let (data, targets) = match load::load(&path) {
        Ok(p) => p,
        Err(err) => { eprintln!("Cannot load '{path}': {err}"); std::process::exit(1) }
    };
    let mut engine = vm::Engine::new(&data, targets);

    // --snapshot N: run N frames and print one plain-text frame (for testing)
    if args.next().as_deref() == Some("--snapshot") {
        for _ in 0..args.next().and_then(|n| n.parse().ok()).unwrap_or(30) { engine.tick(); std::thread::sleep(Duration::from_millis(33)); }
        for row in engine.render(96, 36).pixels().chunks(96) {
            println!("{}", row.iter().map(|p| glyph(p.red(), p.green(), p.blue())).collect::<String>());
        }
        return;
    }

    let mut out = stdout();
    terminal::enable_raw_mode().ok();
    execute!(out, terminal::EnterAlternateScreen, cursor::Hide, EnableMouseCapture).ok();
    let result = run(&mut engine);
    execute!(out, DisableMouseCapture, ResetColor, cursor::Show, terminal::LeaveAlternateScreen).ok();
    terminal::disable_raw_mode().ok();
    if let Err(err) = result { eprintln!("Terminal error: {err}"); }
}
