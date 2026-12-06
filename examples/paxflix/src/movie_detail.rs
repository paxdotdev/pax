#![allow(unused_imports)]

use crate::Movie;
use crate::{CinemaTheme, FilmArtwork};
use curtain_panel::{advance_draft, Sateen, DEFAULT_DRAFT_SPEED};
use pax_kit::pax_engine::api::cursor::CursorStyle;
use pax_kit::*;

#[pax]
#[file("movie_detail.pax")]
pub struct MovieDetail {
    /// Logical bounds of the containing app, independent of the outer window.
    pub view_width: Property<f64>,
    pub view_height: Property<f64>,
    pub light_mode: Property<bool>,
    pub movie: Property<Movie>,
    pub modal_open: Property<bool>,
    pub feedback: Property<String>,
    pub cloth_visible: Property<bool>,
    pub cloth_phase: Property<f64>,
    pub cloth_last_ms: Property<f64>,
}

impl MovieDetail {
    pub fn mount(&mut self, _: &NodeContext) {
        self.cloth_phase.set(Sateen::INITIAL_PHASE);
    }

    pub fn cloth_visibility(&mut self, _: &NodeContext, event: Event<ViewportProximityChange>) {
        self.cloth_visible
            .set_if_neq(event.current.is_in_viewport());
    }

    pub fn resume_cloth(&mut self, ctx: &NodeContext) {
        self.cloth_last_ms.set(ctx.elapsed_time_millis() as f64);
    }

    pub fn billow(&mut self, ctx: &NodeContext) {
        advance_draft(
            ctx,
            &self.cloth_last_ms,
            &self.cloth_phase,
            DEFAULT_DRAFT_SPEED,
        );
    }

    pub fn button_over(&mut self, ctx: &NodeContext, _event: Event<MouseOver>) {
        ctx.set_cursor(CursorStyle::Pointer);
    }

    pub fn button_out(&mut self, ctx: &NodeContext, _event: Event<MouseOut>) {
        ctx.set_cursor(CursorStyle::Auto);
    }

    pub fn close(&mut self, _ctx: &NodeContext, _event: Event<Click>) {
        self.modal_open.set(false);
    }
    pub fn play(&mut self, _ctx: &NodeContext, _event: Event<Click>) {
        self.feedback
            .set("You found your next watch. Playback is a demo.".into());
    }
    pub fn download(&mut self, _ctx: &NodeContext, _event: Event<Click>) {
        self.feedback
            .set("Saved for an imaginary journey. Download is a demo.".into());
    }
}
