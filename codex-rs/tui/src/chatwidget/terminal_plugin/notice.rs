//! A live, non-modal projection of a plugin poll. No tool calls or transcript items.
use super::{Badges, spec, text};
use crate::line_truncation::truncate_line_with_ellipsis_if_overflow;
use crate::render::renderable::Renderable;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Stylize};
use ratatui::text::Line;
use ratatui::widgets::{Block, Widget};
use serde_json::Value;
use std::cell::Cell;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Notice {
    key: usize,
    summary: String,
    details: Vec<String>,
    action: String,
    color: Color,
}

impl Notice {
    pub(super) fn parse(key: usize, row: &Value, color: Color) -> Option<Self> {
        let summary = text(row, "summary");
        if summary.is_empty() {
            return None;
        }
        let details = row["details"]
            .as_array()
            .into_iter()
            .flatten()
            .take(3)
            .filter_map(Value::as_str)
            .map(super::clean_text)
            .filter(|s| !s.is_empty())
            .collect();
        let action = text(row, "action");
        Some(Self {
            key,
            summary,
            details,
            action,
            color,
        })
    }
}

#[derive(Default)]
pub(crate) struct Notices {
    items: Vec<Notice>,
    index: usize,
    expanded: bool,
    // Hit regions come from the last real draw, never from a width estimate.
    regions: Cell<Option<(Rect, Rect, Rect)>>,
}

impl Notices {
    pub(crate) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    pub(crate) fn update(&mut self, badges: &Badges) {
        let items: Vec<_> = badges
            .0
            .iter()
            .filter(|b| !b.hidden && !b.error)
            .filter_map(|b| b.notice.clone())
            .collect();
        if self.items == items {
            return;
        }
        let current = self.items.get(self.index).map(|n| n.key);
        self.index = items
            .iter()
            .position(|n| Some(n.key) == current)
            .unwrap_or(0);
        if items.get(self.index).map(|n| n.key) != current {
            self.expanded = false;
        }
        self.items = items;
        self.regions.set(None);
    }

    pub(crate) fn hit(&self, point: Position) -> Option<Rect> {
        let (body, open, next) = self.regions.get()?;
        [open, next, body].into_iter().find(|r| r.contains(point))
    }
    pub(crate) fn navigate(&mut self, next: bool) -> bool {
        if self.regions.get().is_none() {
            return false;
        }
        if next {
            if self.items.len() < 2 {
                return false;
            }
            self.index = (self.index + 1) % self.items.len();
            self.expanded = false;
        } else {
            self.expanded = !self.expanded;
        }
        self.regions.set(None);
        true
    }
    pub(crate) fn click(&mut self, point: Position) -> Option<usize> {
        let (_, open, next) = self.regions.get()?;
        if open.contains(point) {
            return Some(self.items[self.index].key);
        }
        self.navigate(next.contains(point));
        None
    }
}
impl Renderable for Notices {
    fn desired_height(&self, width: u16) -> u16 {
        let Some(n) = self.items.get(self.index) else {
            return 0;
        };
        if width < 16 {
            return 0;
        }
        3 + if self.expanded {
            1 + n.details.len() as u16
        } else {
            0
        }
    }
    fn render(&self, area: Rect, buf: &mut Buffer) {
        self.regions.set(None);
        let Some(n) = self.items.get(self.index) else {
            return;
        };
        if area.width < 16 || area.height < 3 {
            return;
        }
        let plugin = spec(n.key);
        // Some manifests already include their mark in the dashboard title.
        let title = plugin
            .title
            .strip_prefix(&plugin.mark)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&plugin.title);
        let block = Block::bordered()
            .border_type(ratatui::widgets::BorderType::Rounded)
            .border_style(n.color)
            .title(format!(" {title} ").bold());
        let inner = block.inner(area);
        block.render(area, buf);
        let mut row = Rect::new(inner.x + 1, inner.y, inner.width - 2, 1);
        let mut right = |line: Line<'static>| {
            let width =
                u16::try_from(crate::line_truncation::line_width(&line)).unwrap_or(u16::MAX);
            if width == 0 || width.saturating_add(10) > row.width {
                return Rect::default();
            }
            row.width -= width;
            let slot = Rect::new(row.right(), row.y, width, 1);
            line.render(slot, buf);
            slot
        };
        let next = if self.items.len() > 1 {
            right(Line::from(
                format!("  {}/{} ›", self.index + 1, self.items.len()).fg(n.color),
            ))
        } else {
            Rect::default()
        };
        let open = right(Line::from(
            format!(
                "  {} ▸",
                if n.action.is_empty() {
                    "Open"
                } else {
                    &n.action
                }
            )
            .fg(n.color)
            .bold(),
        ));
        let hint = if self.expanded {
            "  F6 ▴"
        } else {
            "  F6 ▾"
        };
        right(Line::from(hint.dim()));
        let line = Line::from(vec![
            format!("{} ", plugin.mark).fg(n.color),
            n.summary.clone().into(),
        ]);
        truncate_line_with_ellipsis_if_overflow(line, usize::from(row.width)).render(row, buf);
        if self.expanded {
            let hint = format!(
                "/{} to open{}",
                plugin.command,
                if self.items.len() > 1 {
                    "   Shift+F6 next"
                } else {
                    ""
                }
            );
            for (i, line) in n
                .details
                .iter()
                .cloned()
                .map(Line::from)
                .chain([Line::from(hint).dim()])
                .take(usize::from(inner.height - 1))
                .enumerate()
            {
                let slot = Rect::new(inner.x + 1, inner.y + 1 + i as u16, inner.width - 2, 1);
                truncate_line_with_ellipsis_if_overflow(line, usize::from(slot.width))
                    .render(slot, buf);
            }
        }
        self.regions.set(Some((area, open, next)));
    }
}

#[cfg(test)]
mod tests {
    use super::super::Badge;
    use super::*;
    use serde_json::json;

    fn badge(key: usize, summary: &str) -> Badge {
        Badge {
            key,
            notice: Notice::parse(
                key,
                &json!({"summary":summary,"details":["safe\nsecond","third"],"action":"Inspect"}),
                Color::Green,
            ),
            ..Default::default()
        }
    }

    #[test]
    fn plugin_notice_cycles_refreshes_and_clears() {
        let mut notices = Notices::default();
        notices.update(&Badges(vec![badge(0, "A"), badge(1, "B")]));
        let area = Rect::new(3, 4, 80, 3);
        let mut buf = Buffer::empty(area);
        notices.render(area, &mut buf);
        let (_, open, next) = notices.regions.get().unwrap();
        assert_eq!(notices.click((open.x, open.y).into()), Some(0));
        notices.click((next.x, next.y).into());
        notices.render(area, &mut buf);
        assert!(notices.navigate(false));
        notices.update(&Badges(vec![badge(1, "New")]));
        assert!(notices.expanded);
        assert_eq!(notices.desired_height(80), 6);
        notices.render(area, &mut buf);
        let (_, open, _) = notices.regions.get().unwrap();
        assert_eq!(notices.click((open.x, open.y).into()), Some(1));
        notices.update(&Badges(vec![badge(1, "")]));
        assert!(notices.is_empty());
        assert_eq!(notices.hit((open.x, open.y).into()), None);
        assert!(!notices.navigate(false));
    }

    #[test]
    fn plugin_notice_sanitizes_and_fits_narrow_terminals() {
        let mut notices = Notices::default();
        notices.update(&Badges(vec![badge(0, "⛩\u{1b}\u{202e} 実験")]));
        assert_eq!(notices.items[0].summary, "⛩ 実験");
        assert_eq!(notices.items[0].details[0], "safe second");
        for width in 0..60 {
            let area = Rect::new(0, 0, width, notices.desired_height(width));
            notices.render(area, &mut Buffer::empty(area));
            assert_eq!(notices.regions.get().is_some(), width >= 16);
        }
    }
}
