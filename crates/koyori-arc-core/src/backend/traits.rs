use crate::display_list::DisplayList;

pub enum BackendOutput {
    Svg(String),
    CanvasCommands(super::command_buffer::CommandBuffer),
    NativeDrawList(NativeDrawList),
}

pub trait RenderBackend {
    fn render(&self, list: &DisplayList) -> BackendOutput;
    fn name(&self) -> &'static str;
}

#[derive(Debug, Clone, PartialEq)]
pub struct NativeDrawList {
    pub viewport_width: f64,
    pub viewport_height: f64,
    pub ops: Vec<NativeDrawOp>,
    /// The colour of each number an op's `color_id` carries (`ColorId::tag`),
    /// in order of the number. A number with no colour (255) is left out.
    pub palette_refs: Vec<(u16, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum NativeDrawOp {
    FillRect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        color_id: u16,
        radius: f64,
    },
    StrokePath {
        d: String,
        color_id: u16,
        width: f64,
    },
    StrokePolyline {
        points: Vec<(f64, f64)>,
        color_id: u16,
        width: f64,
        dash: Option<String>,
    },
    FillPolygon {
        points: Vec<(f64, f64)>,
        color_id: u16,
    },
    DrawText {
        x: f64,
        y: f64,
        text: String,
        color_id: u16,
        anchor: u8,
        size: f64,
        weight: u16,
    },
    GroupStart {
        task_id: Option<String>,
    },
    GroupEnd,
    /// `FillRect` at an opacity below 1 (`DrawOp::FillRectAlpha`).
    FillRectAlpha {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        color_id: u16,
        radius: f64,
        alpha: f64,
    },
    /// `DrawText` over a halo (`DrawOp::DrawHaloText`).
    DrawHaloText {
        x: f64,
        y: f64,
        text: String,
        color_id: u16,
        anchor: u8,
        size: f64,
        weight: u16,
        halo_color_id: u16,
        halo_width: f64,
    },
    /// `FillPolygon` with an outline (`DrawOp::FillStrokePolygon`).
    FillStrokePolygon {
        points: Vec<(f64, f64)>,
        color_id: u16,
        stroke_color_id: u16,
        stroke_width: f64,
    },
    /// A path stroked at an opacity below 1, dashed when `dash` is given: a
    /// dependency edge drawn faint while another task is highlighted. Added
    /// after the ops before it, so they keep their place in every serialised
    /// form.
    StrokePathAlpha {
        d: String,
        color_id: u16,
        width: f64,
        alpha: f64,
        dash: Option<String>,
    },
}
