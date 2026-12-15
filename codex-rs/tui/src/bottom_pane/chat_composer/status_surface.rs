//! Separate persistent transcript context from the composer's transient hint row.
//! Measurement, rendering, and cursor placement share the same reserved status rectangle.
//! Shortcut help grows above the input, preserving status and close rows below it even when clipped.

use super::*;
use crate::bottom_pane::footer::status_line_right_indicator_line;
use ratatui::layout::Size;

impl ChatComposer {
    pub(crate) fn status_line_area(&self) -> Rect {
        self.footer.status_line_area.get()
    }

    pub(crate) fn status_line_content(&self) -> Option<&StatusLine> {
        self.footer.status_line_value.as_ref()
    }

    pub(super) fn mode_indicator_line(&self, show_cycle_hint: bool) -> Option<Line<'static>> {
        let mut spans: Vec<Span<'static>> = Vec::new();
        if let Some(vim_mode) = self.vim_mode_indicator_span() {
            spans.push(vim_mode);
        }
        if let Some(indicators) = status_line_right_indicator_line(
            self.footer.collaboration_mode_indicator,
            self.footer.goal_status_indicator.as_ref(),
            self.footer.ide_context_active,
            show_cycle_hint,
        ) {
            if !spans.is_empty() {
                spans.push(" | ".dim());
            }
            spans.extend(indicators.spans);
        }
        if spans.is_empty() {
            None
        } else {
            Some(Line::from(spans))
        }
    }

    pub(crate) fn set_status_line(&mut self, status_line: Option<StatusLine>) -> bool {
        if self.footer.status_line_value == status_line {
            return false;
        }
        if status_line
            .as_ref()
            .is_some_and(|status| status.as_native().is_none())
        {
            self.effort_status_line_transition = None;
        }
        *self.footer.labeled_status_line.get_mut() = None;
        self.footer.status_line_value = status_line;
        true
    }

    pub(crate) fn terminal_hit(&self, offset: u16) -> Option<usize> {
        self.footer
            .terminal_hits
            .borrow()
            .iter()
            .find_map(|(key, start, end)| (*start <= offset && offset < *end).then_some(*key))
    }
    pub(crate) fn terminal_plugin_area(&self) -> Option<Rect> {
        self.footer
            .terminal_plugin_area
            .get()
            .filter(|_| self.footer.terminal_plugin_ready)
    }

    pub(crate) fn set_terminal_plugin_ready(&mut self, ready: bool) -> bool {
        let changed = self.footer.terminal_plugin_ready != ready;
        self.footer.terminal_plugin_ready = ready;
        changed
    }

    // Keep measurement, wrapping and link hit testing in the same content rectangle.
    fn terminal_plugin_badge(&self, width: u16) -> Option<Line<'static>> {
        if !self.footer.terminal_plugin_ready || width < 8 {
            return None;
        }
        Some(self.footer.terminal_plugin_badge.layout(width).0)
    }

    pub(crate) fn set_terminal_plugin_badge(
        &mut self,
        badge: crate::chatwidget::terminal_plugin::Badges,
    ) {
        self.footer.terminal_plugin_badge = badge;
    }

    pub(crate) fn set_status_line_enabled(&mut self, enabled: bool) -> bool {
        if self.footer.status_line_enabled == enabled {
            return false;
        }
        self.footer.status_line_enabled = enabled;
        true
    }

    pub(crate) fn set_side_conversation_context_label(&mut self, label: Option<String>) -> bool {
        if self.footer.side_conversation_context_label == label {
            return false;
        }
        self.footer.side_conversation_context_label = label;
        true
    }

    pub(super) fn visible_side_conversation_context_label(&self) -> Option<&str> {
        let label = self.footer.side_conversation_context_label.as_deref()?;
        if !label.ends_with(" to stop & leave") {
            return Some(label);
        }
        // Reconnects and handoffs own the keys. Replay-only threads still allow
        // navigation, even though they cannot accept new turns.
        let (without_stop, _) = label.rsplit_once(" · ")?;
        if self.popup_active()
            || self.footer.hint_override.is_some()
            || self
                .popups
                .restricted_input_mode
                .is_some_and(|mode| mode == RestrictedInputMode::Disconnected || mode.is_handoff())
        {
            if let Some((context, cycle)) = without_stop.rsplit_once(" · ")
                && cycle.ends_with(" to cycle")
            {
                return Some(context);
            }
            return Some(without_stop);
        }
        // Match the empty-composer check for leaving, including uncommitted typing.
        if !self.is_empty() || self.is_in_paste_burst() {
            return Some(without_stop);
        }
        Some(label)
    }

    pub(super) fn status_surface_height(
        &self,
        mut bounds: Size,
        options: ComposerRenderOptions<'_>,
    ) -> u16 {
        let focus = options.status_line_focus();
        if focus == StatusLineFocus::Focused && self.active_status_transition().is_some() {
            bounds.height = bounds.height.min(1);
        }
        // A plugin can contribute the only content on this row.
        let badge = self.terminal_plugin_badge(bounds.width);
        let mut badge_rows = u16::from(badge.is_some() && bounds.height > 0);
        if let Some(badge) = badge {
            bounds.width = bounds.width.saturating_sub(badge.width() as u16 + 2);
        }
        if let Some(label) = crate::fork_update::label(bounds.width) {
            badge_rows = u16::from(bounds.height > 0);
            bounds.width = bounds
                .width
                .saturating_sub(label.chars().count() as u16 + 2);
        }
        self.with_status_surface_content(focus, |status| {
            status
                .map_or(0, |status| status.height(bounds))
                .max(badge_rows)
        })
    }

    pub(super) fn hint_footer_props(&self) -> FooterProps {
        let mut props = self.footer_props();
        if props.status_line_enabled {
            props.status_line_enabled = false;
            props.status_line_value = None;
            props.active_agent_label = None;
        }
        props
    }

    pub(super) fn with_status_surface_content<T>(
        &self,
        focus: StatusLineFocus,
        use_status: impl FnOnce(Option<&StatusLine>) -> T,
    ) -> T {
        if !self.footer.status_line_enabled {
            return use_status(None);
        }
        let status = self.footer.status_line_value.as_ref();
        if status.is_some_and(|status| status.as_native().is_none())
            || self.footer.active_agent_label.is_none()
            || focus == StatusLineFocus::Unfocused
        {
            return use_status(status);
        }
        let mut props = self.footer_props();
        // The viewed agent belongs to native status even during a transient composer hint.
        props.mode = FooterMode::ComposerHasDraft;
        props.is_task_running = false;
        let next = passive_footer_status_line(&props);
        let mut labeled = self.footer.labeled_status_line.borrow_mut();
        // Preserve wrapped rows while the effective line, including the label style, stays equal.
        if *labeled != next {
            *labeled = next;
        }
        use_status(labeled.as_ref())
    }

    fn active_status_transition(&self) -> Option<&EffortStatusLineTransition> {
        self.effort_status_line_transition
            .as_ref()
            .filter(|transition| !transition.is_finished())
    }

    pub(super) fn render_status_surface(
        &self,
        area: Rect,
        buf: &mut Buffer,
        options: ComposerRenderOptions<'_>,
    ) {
        self.footer.terminal_plugin_area.set(None);
        let mut area = area;
        if !area.is_empty()
            && let Some(badge) = self.terminal_plugin_badge(area.width)
        {
            let width = badge.width() as u16;
            *self.footer.terminal_hits.borrow_mut() =
                self.footer.terminal_plugin_badge.layout(area.width).1;
            let slot = Rect::new(area.right() - width, area.bottom() - 1, width, 1);
            if self.footer.terminal_plugin_badge.pulsing()
                && let Some(requester) = &self.frame_requester
            {
                requester.schedule_frame_in(std::time::Duration::from_millis(60));
            }
            self.footer.terminal_plugin_area.set(Some(slot));
            ratatui::widgets::Widget::render(badge, slot, buf);
            area.width = area.width.saturating_sub(width + 2);
        }
        if !area.is_empty()
            && let Some(label) = crate::fork_update::label(area.width)
        {
            let line = Line::from(label.cyan());
            let width = line.width() as u16;
            let slot = Rect::new(area.right() - width, area.bottom() - 1, width, 1);
            ratatui::widgets::Widget::render(line, slot, buf);
            area.width = area.width.saturating_sub(width + 2);
        }
        self.footer.status_line_area.set(area);
        if area.is_empty() {
            return;
        }
        let focus = options.status_line_focus();
        self.with_status_surface_content(focus, |status| {
            if focus == StatusLineFocus::Focused
                && let Some(transition) = self.active_status_transition()
            {
                let target = status.and_then(StatusLine::as_native).cloned();
                if let Some(frame) = transition.render_line(target, area.width) {
                    StatusLine::from(frame).render(area, buf, focus);
                }
                if let Some(requester) = &self.frame_requester {
                    requester.schedule_frame_in(EFFORT_STATUS_LINE_FRAME_TICK);
                }
            } else if let Some(status) = status {
                status.render(area, buf, focus);
            }
        });
    }
}

impl ComposerRenderOptions<'_> {
    fn status_line_focus(self) -> StatusLineFocus {
        if self.unfocused {
            StatusLineFocus::Unfocused
        } else {
            StatusLineFocus::Focused
        }
    }
}

#[cfg(test)]
#[path = "status_surface_tests.rs"]
mod tests;
