use crate::terminal_palette;
use crate::terminal_palette::StdoutColorLevel;
use ratatui::style::Color;
use ratatui::style::Style;
use std::ops::Range;

pub(crate) fn highlights(text: &str) -> Vec<(Range<usize>, Style)> {
    let mut hits = codex_utils_string::ultracode_ranges(text).peekable();
    if hits.peek().is_none() {
        return Vec::new();
    }
    // Unit tests use the scoped terminal palette, independent of the test runner's tty.
    #[cfg(not(test))]
    if std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()) {
        return Vec::new();
    }
    let level = terminal_palette::effective_stdout_color_level();
    let light = terminal_palette::default_bg().is_some_and(crate::color::is_light);
    let colors = match level {
        StdoutColorLevel::Unknown => return Vec::new(),
        StdoutColorLevel::Ansi16 => [
            Color::Red,
            Color::LightRed,
            Color::Yellow,
            Color::LightGreen,
            Color::Green,
            Color::Cyan,
            Color::LightBlue,
            Color::Blue,
            Color::Magenta,
        ],
        _ => {
            let rgb = if light {
                [
                    (180, 32, 45),
                    (182, 70, 0),
                    (149, 102, 0),
                    (90, 118, 0),
                    (0, 124, 66),
                    (0, 114, 128),
                    (0, 96, 190),
                    (85, 62, 198),
                    (159, 40, 161),
                ]
            } else {
                [
                    (255, 108, 118),
                    (255, 158, 83),
                    (255, 218, 93),
                    (178, 226, 91),
                    (84, 220, 142),
                    (70, 218, 229),
                    (100, 180, 255),
                    (160, 144, 255),
                    (232, 134, 246),
                ]
            };
            rgb.map(|c| terminal_palette::best_color_for_level(c, level))
        }
    };
    hits.flat_map(|hit| {
        hit.zip(colors)
            .map(|(i, c)| (i..i + 1, Style::default().fg(c)))
    })
    .collect()
}

#[cfg(test)]
pub(crate) fn with_test_colors<T>(render: impl FnOnce() -> T) -> T {
    terminal_palette::with_test_palette(None, render)
}

#[test]
fn ultracode_obeys_terminal_color_depth() {
    for level in [
        StdoutColorLevel::Unknown,
        StdoutColorLevel::Ansi16,
        StdoutColorLevel::Ansi256,
        StdoutColorLevel::TrueColor,
    ] {
        terminal_palette::with_test_palette_for_level(None, level, || {
            let hits = highlights("✨ULTRACODE!");
            if level == StdoutColorLevel::Unknown {
                assert!(hits.is_empty());
                return;
            }
            assert_eq!(hits.len(), 9);
            for (i, (range, style)) in hits.iter().enumerate() {
                assert_eq!(*range, (3 + i)..(4 + i));
                assert_ne!(style.fg, None);
                if i > 0 {
                    assert_ne!(style.fg, hits[i - 1].1.fg);
                }
            }
        });
    }
}
