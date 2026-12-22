//! What's on each page. The settings themselves are explained in yank.toml
//! (src/config.rs); here only as much as you need to choose.

use eframe::egui::RichText;

use crate::hotkey;
use crate::preview;
use crate::theme;
use crate::widgets::Form;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    General,
    Recording,
    Audio,
    Hotkeys,
    Files,
    Notifications,
    Fps,
}

pub const PAGES: [(Page, &str); 7] = [
    (Page::General, "General"),
    (Page::Recording, "Recording"),
    (Page::Audio, "Audio"),
    (Page::Hotkeys, "Hotkeys"),
    (Page::Files, "Clips and screenshots"),
    (Page::Notifications, "Notifications"),
    (Page::Fps, "FPS counter"),
];

/// General is in main.rs: it has the import and file buttons.
pub fn show(page: Page, f: &mut Form) {
    match page {
        Page::General => {}
        Page::Recording => recording(f),
        Page::Audio => audio(f),
        Page::Hotkeys => hotkeys(f),
        Page::Files => files(f),
        Page::Notifications => notifications(f),
        Page::Fps => fps(f),
    }
}

fn recording(f: &mut Form) {
    f.card("When", |f| {
        f.choice("recording.mode", "Record", "", &[("always", "All the time"), ("apps", "While a program runs")]);
        let apps = f.store.text("recording.mode") == "apps";
        f.when(apps, |f| {
            f.programs(
                "recording.apps",
                "Programs",
                "List the games themselves: \"steam\" would record whenever Steam is open.",
            );
        });
    });
    f.card("What", |f| {
        f.number("recording.buffer_seconds", "Length", "How much of the past is kept in RAM and saved as a clip.", 5..=3600, " s");
        f.monitor("recording.monitor", "Monitor", "Screenshots are of this one too.", false);
        f.number("recording.framerate", "Frame rate", "", 1..=240, " fps");
        f.switch("recording.draw_mouse", "Show the mouse cursor", "");
        let ram = f.store.config().as_ref().ok().and_then(|c| {
            Some(c.bitrate_bps()? / 8 * (c.recording.buffer_seconds as u64 + 2) / 1_000_000)
        });
        if let Some(mb) = ram {
            f.ui.label(RichText::new(format!("The buffer takes about {mb} MB of RAM.")).small().color(theme::WEAK));
        }
    });
    f.card("Quality", |f| {
        f.suggest(
            "recording.encoder",
            "Encoder",
            "",
            &[
                ("h264_amf", "AMD"),
                ("hevc_amf", "AMD, smaller files"),
                ("h264_nvenc", "NVIDIA"),
                ("hevc_nvenc", "NVIDIA, smaller files"),
                ("h264_qsv", "Intel"),
                ("libx264", "processor, heavy"),
            ],
        );
        f.suggest("recording.bitrate", "Bitrate", "", &[("10M", ""), ("20M", ""), ("35M", ""), ("50M", ""), ("80M", "")]);
    });
    f.card("ffmpeg", |f| {
        f.text("recording.ffmpeg", "Program", "A name on PATH or the full path of ffmpeg.exe.", "ffmpeg");
        f.words("recording.extra_encoder_args", "Extra arguments", "Added after the encoder settings.", "-quality quality");
        f.text("recording.video_filter", "Video filter", "Empty is right for most: chosen by the encoder. \"none\" for no filter.", "automatic");
    });
}

fn audio(f: &mut Form) {
    f.card("", |f| {
        f.choice(
            "audio.mode",
            "Sound in clips",
            "",
            &[("system", "Everything you hear"), ("apps", "Only some programs"), ("off", "No sound")],
        );
        let apps = f.store.text("audio.mode") == "apps";
        f.when(apps, |f| {
            f.programs("audio.apps", "Programs", "Everything else stays out of your clips.");
        });
        f.suggest("audio.bitrate", "Bitrate", "", &[("128k", ""), ("160k", ""), ("192k", ""), ("320k", "")]);
    });
}

fn hotkeys(f: &mut Form) {
    let keys = [
        ("hotkeys.clip", "Save a clip", ""),
        ("hotkeys.screenshot", "Screenshot", "The recorded monitor, as it is."),
        ("hotkeys.region", "Region screenshot", "Drag a box, and draw on it first if you like."),
        ("hotkeys.fps", "FPS counter on/off", ""),
    ];
    f.card("", |f| {
        for (path, label, hint) in keys {
            f.hotkey(path, label, hint);
        }
    });
    let set: Vec<_> = keys
        .iter()
        .filter_map(|(path, label, _)| Some((*label, hotkey::parse(&f.store.text(path)).ok()?)))
        .collect();
    let mut notes = Vec::new();
    for (i, (label, a)) in set.iter().enumerate() {
        for (other, b) in &set[i + 1..] {
            if (a.vk, a.modifiers) == (b.vk, b.modifiers) {
                notes.push(format!("\"{label}\" and \"{other}\" have the same keys: only one will work."));
            }
        }
        // Letters, digits and Space, alone or with Shift.
        if matches!(a.vk, 0x20 | 0x30..=0x5A) && a.modifiers & !hotkey::MOD_SHIFT == 0 {
            notes.push(format!("\"{label}\" takes a key you type with. Add Ctrl or Alt."));
        }
    }
    for note in notes {
        f.ui.label(RichText::new(note).color(theme::WARN));
    }
}

/// How clips and screenshots are sorted.
fn sorting(f: &mut Form, section: &str) {
    let p = |key: &str| format!("{section}.{key}");
    f.switch(&p("program_folders"), "A folder per program", "");
    f.switch(&p("month_folders"), "A folder per month", "");
    f.switch(&p("program_name"), "Program in the file name", "");
    let on = |key: &str| f.store.bool(&p(key));
    let example = format!(
        "{}{}{}_2026-12-24_18-00-00.{}",
        if on("program_folders") { "eldenring\\" } else { "" },
        if on("month_folders") { "2026-12\\" } else { "" },
        if on("program_name") { "eldenring" } else { "Yank" },
        f.store.text(&p("format")),
    );
    f.ui.label(RichText::new(format!("Example: {example}")).small().color(theme::WEAK));
}

fn files(f: &mut Form) {
    f.card("Clips", |f| {
        f.folder("clips.folder", "Folder", "", "Videos\\Yank");
        sorting(f, "clips");
        f.choice("clips.format", "Format", "", &[("mp4", "MP4"), ("mkv", "MKV"), ("mov", "MOV")]);
    });
    f.card("Screenshots", |f| {
        f.folder("screenshots.folder", "Folder", "", "same as clips");
        sorting(f, "screenshots");
        f.choice("screenshots.format", "Format", "", &[("png", "PNG, lossless"), ("jpg", "JPG, smaller")]);
        f.switch("screenshots.clipboard", "Copy to the clipboard too", "");
        f.switch("screenshots.region_help", "Show the drawing keys", "The strip at the top of a region screenshot. Never in the picture.");
    });
    f.card("Preview", |f| {
        f.switch(
            "screenshots.preview",
            "Show the picture in a corner",
            "Click it to open, drag it into another program, right-click to close.",
        );
        let on = f.store.bool("screenshots.preview");
        f.when(on, |f| {
            f.number("screenshots.preview_size", "Size", "The longest side.", 100..=1000, " px");
            f.number("screenshots.preview_seconds", "Stays for", "", 1..=60, " s");
        });
    });
}

fn notifications(f: &mut Form) {
    let cfg = f.store.config().clone().ok();
    f.card("", |f| {
        f.choice(
            "notification.style",
            "Saved clips and screenshots",
            "Messages from Yank itself always use the full box.",
            &[("full", "Full box"), ("minimal", "Small text"), ("flash", "Flash the FPS counter"), ("off", "Nothing")],
        );
        f.switch("notification.beep", "Beep when nothing can be shown", "");
    });
    f.card("Where", |f| {
        f.ui.label(RichText::new("Drag them to the corner you want.").small().color(theme::WEAK));
        if let Some(cfg) = &cfg {
            f.ui.vertical_centered(|ui| preview::screen(ui, f.store, cfg));
        }
        f.monitor("notification.monitor", "Monitor", "The one with the active window, or always the same.", true);
        f.corner("notification.position", "Messages", "", false);
        f.corner("notification.clip_position", "Clip saved", "", true);
        f.corner("notification.preview_position", "Screenshot preview", "", true);
        f.corner("notification.screenshot_position", "Screenshot saved", "The text, only without the preview.", true);
    });
    f.card("Look", |f| {
        if let Some(cfg) = &cfg {
            preview::notifications(f.ui, cfg);
            f.ui.add_space(4.0);
        }
        f.ui.label(RichText::new("Full box").strong());
        look(f, "notification");
        f.ui.separator();
        f.ui.label(RichText::new("Small text").strong());
        look(f, "notification.minimal");
    });
    f.card("Flash", |f| {
        let on = f.store.text("notification.style") == "flash";
        f.when(on, |f| {
            f.choice("notification.flash.mode", "Flash", "", &[("box", "The whole box"), ("border", "An outline")]);
            f.number("notification.flash.ms", "Takes", "", 150..=3000, " ms");
            f.number("notification.flash.border", "Outline", "", 1..=16, " px");
            f.color("notification.flash.clip", "Clip", "", None);
            f.color("notification.flash.clip_text", "Text on it", "", Some(("auto", "Auto")));
            f.color("notification.flash.screenshot", "Screenshot", "", None);
            f.color("notification.flash.screenshot_text", "Text on it", "", Some(("auto", "Auto")));
        });
    });
}

/// The settings every kind of panel has.
fn look(f: &mut Form, section: &str) {
    let p = |key: &str| format!("{section}.{key}");
    f.number(&p("size"), "Text size", "", 8..=72, " px");
    f.color(&p("color"), "Text", "", None);
    f.percent(&p("opacity"), "Opacity", 10);
    f.switch(&p("background"), "Box behind the text", "");
    let on = f.store.bool(&p("background"));
    f.when(on, |f| {
        f.color(&p("background_color"), "Box", "", None);
        f.percent(&p("background_opacity"), "Box opacity", 0);
        f.number(&p("radius"), "Rounded corners", "", 0..=32, " px");
    });
    f.padding(&p("padding"));
}

fn fps(f: &mut Form) {
    let cfg = f.store.config().clone().ok();
    f.card("", |f| {
        f.switch("fps.enabled", "On when Yank starts", "The hotkey switches it either way.");
        f.choice("fps.mode", "Show it for", "", &[("list", "Only some programs"), ("auto", "Anything that draws frames")]);
        let list = f.store.text("fps.mode") != "auto";
        f.when(list, |f| {
            f.programs("fps.apps", "Programs", "What they start counts too: \"steam\" covers every game started from Steam.");
        });
        f.choice(
            "fps.counter",
            "Shows",
            "",
            &[("fps ms", "144fps 7ms"), ("ms fps", "7ms 144fps"), ("fps", "144fps"), ("ms", "7ms")],
        );
        f.corner("fps.position", "Corner", "", false);
    });
    f.card("Look", |f| {
        if let Some(cfg) = &cfg {
            preview::counter(f.ui, cfg);
            f.ui.add_space(4.0);
        }
        look(f, "fps");
        f.color("fps.not_recording_color", "Text while not recording", "", Some(("", "No change")));
    });
    f.ui.label(
        RichText::new(
            "Reading frame rates needs your Windows user in the \"Performance Log Users\" group, \
             or Yank running as administrator. yank.toml has the steps.",
        )
        .small()
        .color(theme::WEAK),
    );
}
