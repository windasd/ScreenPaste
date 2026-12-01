//! The editor's transport (C# `RecordingEditorWindow` playback and timeline): play and
//! pause, the playhead, the trim span with its two handles, and the strip that shows them.
//! It drives the decoder thread ([`Player`]) and keeps the playhead where the last frame
//! shown says.

use std::thread::JoinHandle;

use screenpaste_core::geom::Rect;
use screenpaste_core::recording::preview::scrub_time;
use screenpaste_core::recording::trim::{
    Grab, TimeAxis, Trim, clamp_position, min_trim_gap, step_frame, time_readout,
};

use super::preview::{Inbox, Player};
use super::widgets::Theme;
use crate::gfx::paint::Painter;

/// Sizes on the timeline strip, in DIPs (C# `TrackH`, `HandleW`, `HandleH`, `MarkerH`).
const TRACK_H: f64 = 6.0;
const HANDLE_W: f64 = 10.0;
const HANDLE_H: f64 = 22.0;
const MARKER_W: f64 = 2.0;
const MARKER_H: f64 = 26.0;

pub(super) struct Transport {
    /// The decoder thread, attached once the window exists.
    player: Option<Player>,
    fps: u32,
    /// The decoder has reported (with or without a length).
    opened: bool,
    /// The clip's length, once the decoder has read it (`None` until then, or when it could
    /// not: the timeline then stays inert and an export takes the whole clip).
    duration: Option<f64>,
    pub trim: Trim,
    pub position: f64,
    pub playing: bool,
    drag: Option<Grab>,
}

impl Transport {
    pub fn new(fps: u32) -> Transport {
        Transport {
            player: None,
            fps: fps.max(1),
            opened: false,
            duration: None,
            trim: Trim::whole(0.0),
            position: 0.0,
            playing: false,
            drag: None,
        }
    }

    pub fn attach(&mut self, player: Player) {
        self.player = Some(player);
    }

    /// Stop the decoder thread and hand back its handle to join.
    pub fn stop_player(&mut self) -> Option<JoinHandle<()>> {
        self.player.as_mut().and_then(Player::stop)
    }

    /// What the decoder thread has posted.
    pub fn take_inbox(&self) -> Inbox {
        self.player.as_ref().map(Player::take).unwrap_or_default()
    }

    fn play(&self, from: f64, start: f64, end: f64) {
        if let Some(p) = &self.player {
            p.play(from, start, end);
        }
    }

    fn show(&self, t: f64) {
        if let Some(p) = &self.player {
            p.show(t);
        }
    }

    fn pause(&self) {
        if let Some(p) = &self.player {
            p.pause();
        }
    }

    /// The decoder has reported on the clip (an export is possible from then on).
    pub fn has_opened(&self) -> bool {
        self.opened
    }

    pub fn duration(&self) -> Option<f64> {
        self.duration
    }

    /// The clip's length is known (C# `_duration > 0`).
    pub fn is_ready(&self) -> bool {
        self.duration.is_some()
    }

    fn length(&self) -> f64 {
        self.duration.unwrap_or(0.0)
    }

    fn gap(&self) -> f64 {
        min_trim_gap(self.fps)
    }

    /// The decoder read the clip's length: keep all of it and start the loop so the user sees
    /// the take at once (C# `OnMediaOpened`); with no length, show the first frame.
    pub fn opened(&mut self, duration: Option<f64>) {
        self.opened = true;
        self.duration = duration;
        self.trim = Trim::whole(duration.unwrap_or(0.0));
        if duration.is_some() {
            self.set_playing(true);
        } else {
            self.show(0.0);
        }
    }

    /// A frame showed: while playing, it moves the playhead.
    pub fn on_frame(&mut self, time: f64) {
        if self.playing {
            self.position = clamp_position(time, self.length());
        }
    }

    /// The decoder stopped at the end with nothing to loop.
    pub fn on_stopped(&mut self) {
        self.playing = false;
    }

    pub fn toggle(&mut self) {
        self.set_playing(!self.playing);
    }

    /// Play from the playhead (or the trim start when it is outside the span), or pause.
    pub fn set_playing(&mut self, play: bool) {
        if !self.is_ready() {
            self.playing = false;
            return;
        }
        if !play && !self.playing {
            // Already paused: nothing to stop.
            return;
        }
        self.playing = play;
        if play {
            self.position = self.trim.play_from(self.position);
            self.play(self.position, self.trim.start, self.trim.end);
        } else {
            self.pause();
        }
    }

    /// Move the playhead to `t` and show the frame there.
    pub fn seek(&mut self, t: f64) {
        self.position = clamp_position(t, self.length());
        self.show(scrub_time(self.position, self.duration, self.fps));
    }

    /// The trim changed while playing: carry on inside the new span.
    fn replay(&mut self) {
        if self.playing {
            self.position = self.trim.play_from(self.position);
            self.play(self.position, self.trim.start, self.trim.end);
        }
    }

    pub fn readout(&self) -> String {
        time_readout(self.position, self.trim)
    }

    fn axis(&self, width: f64) -> TimeAxis {
        TimeAxis {
            duration: self.length(),
            width,
        }
    }

    // ------------------------------------------------------------ timeline ---

    /// A press `x` px into a timeline `width` px wide: grab a handle, or jump the playhead
    /// there (C# `Timeline_MouseDown`). False when there is nothing to grab yet.
    pub fn press(&mut self, x: f64, width: f64) -> bool {
        if !self.is_ready() {
            return false;
        }
        let axis = self.axis(width);
        let grab = axis.grab(x, self.trim);
        self.drag = Some(grab);
        if grab == Grab::Playhead {
            self.set_playing(false);
            self.seek(axis.x_to_time(x));
        }
        true
    }

    /// The pointer moved to `x` with a handle or the playhead held (C# `Timeline_MouseMove`):
    /// a handle scrubs the frame under it.
    pub fn drag_to(&mut self, x: f64, width: f64) {
        let Some(grab) = self.drag else {
            return;
        };
        let t = self.axis(width).x_to_time(x);
        match grab {
            Grab::Start => {
                self.trim = self.trim.with_start(t, self.gap());
                self.set_playing(false);
                self.seek(self.trim.start);
            }
            Grab::End => {
                self.trim = self.trim.with_end(t, self.gap(), self.length());
                self.set_playing(false);
                self.seek(self.trim.end);
            }
            Grab::Playhead => self.seek(t),
        }
    }

    pub fn release(&mut self) {
        self.drag = None;
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Whether `x` is over a trim handle (the resize cursor).
    pub fn over_handle(&self, x: f64, width: f64) -> bool {
        self.is_ready() && self.axis(width).grab(x, self.trim) != Grab::Playhead
    }

    // ----------------------------------------------------------------- keys ---

    /// One frame back or forward (the arrow keys).
    pub fn step(&mut self, direction: i32) {
        self.set_playing(false);
        self.seek(step_frame(
            self.position,
            self.fps,
            direction,
            self.length(),
        ));
    }

    /// To the trim start (Home) or end (End).
    pub fn jump(&mut self, to_end: bool) {
        self.set_playing(false);
        self.seek(if to_end {
            self.trim.end
        } else {
            self.trim.start
        });
    }

    /// Trim in (I) or out (O) at the playhead.
    pub fn mark(&mut self, out: bool) {
        if !self.is_ready() {
            return;
        }
        self.trim = if out {
            self.trim.with_end(self.position, self.gap(), self.length())
        } else {
            self.trim.with_start(self.position, self.gap())
        };
        self.replay();
    }
}

/// Paint the strip: the track, the kept span, the two handles and the playhead.
pub(super) fn paint(p: &Painter, rect: Rect, t: &Transport, theme: &Theme, s: f64) {
    let axis = t.axis(rect.width);
    let mid = rect.y + rect.height / 2.0;
    let track_h = TRACK_H * s;
    let track = Rect::new(rect.x, mid - track_h / 2.0, rect.width, track_h);
    p.fill_rounded(track, track_h / 2.0, theme.control);
    if !t.is_ready() {
        return;
    }
    let x1 = rect.x + axis.time_to_x(t.trim.start);
    let x2 = rect.x + axis.time_to_x(t.trim.end);
    let span = Rect::new(x1, track.y, (x2 - x1).max(0.0), track_h);
    p.fill_rect(span, theme.accent.with_alpha(0x88));
    let (hw, hh) = (HANDLE_W * s, HANDLE_H * s);
    for x in [x1, x2] {
        let handle = Rect::new(x - hw / 2.0, mid - hh / 2.0, hw, hh);
        p.fill_rounded(handle, 3.0 * s, theme.accent);
    }
    let (mw, mh) = (MARKER_W * s, MARKER_H * s);
    let x = rect.x + axis.time_to_x(t.position);
    p.fill_rect(Rect::new(x - mw / 2.0, mid - mh / 2.0, mw, mh), theme.text);
}
