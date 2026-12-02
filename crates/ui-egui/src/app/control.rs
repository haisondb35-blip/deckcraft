use craft::automation::control::ControlChannel;
use craft::automation::screenshot::settle_ms;
use craft::ui::runtime::{frame, windows::WindowHost};

use super::SlideApp;
use crate::control;

impl SlideApp {
    /// The `--control` channel (`pane` false) or the Claude pane's own (`pane` true).
    fn channel_slot(&mut self, pane: bool) -> &mut Option<ControlChannel> {
        if pane { &mut self.assistant_control } else { &mut self.control }
    }

    /// Runs `f` on each open channel, the `--control` one and then the Claude pane's, with the
    /// channel taken out of the app while `f` runs.
    fn each_channel(&mut self, mut f: impl FnMut(&mut Self, &mut ControlChannel)) {
        for pane in [false, true] {
            let Some(mut channel) = self.channel_slot(pane).take() else { continue };
            f(self, &mut channel);
            *self.channel_slot(pane) = Some(channel);
        }
    }

    /// Drains requests between injected gestures, once a frame before its input: a request is input, which enters a
    /// frame's first pass only, and the command states the frame's passes show are taken after it ran.
    pub(crate) fn drain_control(&mut self, ctx: &egui::Context) {
        // Open from the start and listed for the other Craft apps (once).
        self.assistant.share(ctx);
        // The Claude pane's own channel, from the assistant it started.
        if let Some(rx) = self.assistant.control_rx.take() {
            self.assistant_control = Some(ControlChannel::new(rx));
        }
        let host = WindowHost::of(ctx);
        self.each_channel(|app, channel| {
            if host.injected_idle() {
                channel.poll_access_trees(ctx);
            }
            while host.injected_idle() {
                let Some(request) = channel.next_request() else { break };
                let reply = control::handle(app, ctx, &request);
                channel.settle(request, reply, control::document_id(app), settle_ms(ctx.global_style().animation_time));
            }
            let document = control::document_id(app);
            channel.captures.note_windows(&host, document);
            let finished = channel.captures.drain(craft::ui::runtime::motion::now(), document);
            control::finish_captures(app, channel, finished);
        });
    }

    /// Polls input after each pass and issues captures only after the accepted layout.
    /// A rerun contributes no capture settling pass or issue.
    pub(crate) fn issue_captures(&mut self, ui: &mut egui::Ui) {
        let host = WindowHost::of(ui.ctx());
        let rerun = frame::will_rerun(ui.ctx());
        let ctx = ui.ctx().clone();
        self.each_channel(|app, channel| {
            // PLAN: plan error: input polling belongs at UI pass end, not in the logic phase specified by writer note 1
            channel.poll_input(&host);
            if rerun {
                return;
            }
            let document = control::document_id(app);
            channel.captures.note_windows(&host, document);
            channel.captures.note_pass();
            let finished = channel.captures.issue(&host, craft::ui::runtime::motion::now(), document);
            control::finish_captures(app, channel, finished);
            // A capture settles over passes and waits out its delay, and the renderer reads an issued one back as it submits
            // a later frame; an idle window would draw no more of them.
            if channel.captures.any_unissued() || channel.captures.any_pending() {
                ctx.request_repaint();
            }
        });
    }
}
