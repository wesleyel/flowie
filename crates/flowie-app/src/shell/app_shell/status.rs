//! Cached page state, flushing, sync pump, and toast/status plumbing for `AppShell`.

use std::time::Duration;

use gpui::{App, Context};

use super::AppShell;
use crate::command_schema::SettingsTabId;
use crate::page::PageRoute;

impl AppShell {
    pub fn sync_cached_page_state(&mut self, cx: &App) {
        let ph = self.page_host.read(cx);
        self.cached_route = ph.active_route(cx);
        self.cached_zoom = ph.current_zoom(cx);
        self.cached_can_back = ph.can_back();
        self.cached_can_forward = ph.can_forward();
    }

    pub fn flush(&mut self, cx: &mut App) -> Result<(), String> {
        self.cancel_active_composition(None, cx);
        #[cfg(test)]
        {
            self.test_flush_calls.set(self.test_flush_calls.get() + 1);
            if let Some(err) = self.test_flush_error.borrow().clone() {
                return Err(err);
            }
        }
        self.sync_cached_page_state(cx);
        let zoom = self.cached_zoom;
        let place = self.window_state.observed_place().cloned();
        self.page_host.update(cx, |ph, cx| {
            ph.node_page.update(cx, |np, cx| np.save_scroll_meta(cx));
        });
        self.file_service.update(cx, |fs, cx| fs.flush_config_sync(cx));
        self.session.update(cx, |s, _| {
            s.set_meta("zoom", &zoom.to_string());
            if let Some(p) = place {
                s.set_meta("window", &p.encode());
            }
            s.flush()
        })
    }

    /// Flushes pending state right before an explicit `cx.quit()`, recording that
    /// `cx.on_app_quit` does not need to repeat the same disk flush.
    pub fn flush_for_quit(&mut self, cx: &mut App) -> Result<(), String> {
        self.flush(cx)?;
        self.quit_flush_settled.set(true);
        Ok(())
    }

    /// Flushes pending state during `cx.on_app_quit`, skipping duplicate work when
    /// an explicit quit path already flushed or the user chose to quit without saving.
    pub fn flush_on_app_quit(&mut self, cx: &mut App) -> Result<(), String> {
        if self.quit_flush_settled.replace(false) {
            return Ok(());
        }
        self.flush(cx)
    }

    #[cfg(test)]
    pub(crate) fn is_quit_flush_settled(&self) -> bool {
        self.quit_flush_settled.get()
    }

    pub fn set_tray_available(&mut self, available: bool, cx: &mut App) {
        self.page_host.update(cx, |ph, cx| ph.set_tray_available(available, cx));
    }

    pub fn record_whats_new_if_pending(&mut self, cx: &mut Context<Self>) {
        if let Some(ver) = self.whats_new_pending_record.take() {
            self.config.update(cx, |store, cx| {
                store.update(cx, |c| c.seen_version = Some(ver));
            });
        }
    }

    pub(super) fn is_sync_editing_locked(&self, cx: &App) -> bool {
        matches!(self.page_host.read(cx).active_route(cx), PageRoute::Settings(SettingsTabId::Sync))
    }

    pub(super) fn ensure_sync_pump(&mut self, cx: &mut Context<Self>) {
        let running = self.session.read(cx).sync.session.is_some();
        if !running {
            self.sync_pump_task = None;
            return;
        }
        if self.sync_pump_task.is_some() {
            return;
        }
        self.sync_pump_task = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let keep_going = this
                .update(cx, |shell, cx| {
                    shell.session.update(cx, |s, cx| s.pump_sync(cx));
                    shell.session.read(cx).sync.session.is_some()
                })
                .unwrap_or(false);
            if !keep_going {
                let _ = this.update(cx, |shell, _| {
                    shell.sync_pump_task = None;
                });
                break;
            }
        }));
    }

    pub fn show_toast(&mut self, msg: String, cx: &mut Context<Self>) {
        self.toast = Some(msg);
        self.toast_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let _ = this.update(cx, |shell, cx| {
                shell.toast = None;
                shell.toast_timer = None;
                cx.notify();
            });
        }));
        cx.notify();
    }
}
