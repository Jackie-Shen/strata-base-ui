//! 双线吞吐趋势与 PCIe 迷你趋势。曲线各自归一化，仅比较趋势。

use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme};

use crate::theme;

const GRID: Color = Color::from_rgba(1.0, 1.0, 1.0, 0.045);

pub struct ThroughputChart {
    pub decode: Vec<f32>,
    pub prefill: Vec<f32>,
    pub live: bool,
}

impl canvas::Program<crate::app::Message, Theme, Renderer> for ThroughputChart {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<Geometry<Renderer>> {
        let mut frame = Frame::new(renderer, bounds.size());

        for i in 0..=4 {
            let y = bounds.height * i as f32 / 4.0;
            frame.stroke(
                &Path::line(Point::new(0.0, y), Point::new(bounds.width, y)),
                Stroke::default().with_color(GRID).with_width(1.0),
            );
        }

        let pad_x = 2.0;
        let pad_y = 8.0;
        let width = (bounds.width - pad_x * 2.0).max(1.0);
        let height = (bounds.height - pad_y * 2.0).max(1.0);

        if self.live && !self.decode.is_empty() {
            draw_series(
                &mut frame,
                &self.decode,
                width,
                height,
                pad_x,
                pad_y,
                theme::ACCENT,
            );
        }
        if self.live && !self.prefill.is_empty() {
            draw_series(
                &mut frame,
                &self.prefill,
                width,
                height,
                pad_x,
                pad_y,
                theme::BLUE,
            );
        }

        vec![frame.into_geometry()]
    }
}

fn draw_series(
    frame: &mut Frame<Renderer>,
    values: &[f32],
    width: f32,
    height: f32,
    pad_x: f32,
    pad_y: f32,
    color: Color,
) {
    let max = values.iter().copied().fold(f32::MIN, f32::max).max(0.001);
    let min = values.iter().copied().fold(f32::MAX, f32::min);
    let span = (max - min).max(0.001);
    let step = width / (values.len().max(2) - 1) as f32;

    let path = Path::new(|builder| {
        for (index, value) in values.iter().enumerate() {
            let x = pad_x + index as f32 * step;
            let normalized = (value - min) / span;
            let y = pad_y + (1.0 - normalized) * height;
            if index == 0 {
                builder.move_to(Point::new(x, y));
            } else {
                builder.line_to(Point::new(x, y));
            }
        }
    });

    frame.stroke(&path, Stroke::default().with_color(color).with_width(1.7));
}

pub struct SparkChart {
    pub values: Vec<f32>,
    pub color: Color,
}

impl canvas::Program<crate::app::Message, Theme, Renderer> for SparkChart {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<Geometry<Renderer>> {
        let mut frame = Frame::new(renderer, bounds.size());

        if self.values.is_empty() {
            return vec![frame.into_geometry()];
        }

        let width = bounds.width.max(1.0);
        let height = bounds.height.max(1.0);
        let max = self
            .values
            .iter()
            .copied()
            .fold(f32::MIN, f32::max)
            .max(0.001);
        let min = self.values.iter().copied().fold(f32::MAX, f32::min);
        let span = (max - min).max(0.001);
        let step = width / (self.values.len().max(2) - 1) as f32;

        let path = Path::new(|builder| {
            for (index, value) in self.values.iter().enumerate() {
                let x = index as f32 * step;
                let y = (1.0 - (value - min) / span) * (height - 4.0) + 2.0;
                if index == 0 {
                    builder.move_to(Point::new(x, y));
                } else {
                    builder.line_to(Point::new(x, y));
                }
            }
        });

        frame.stroke(
            &path,
            Stroke::default().with_color(self.color).with_width(1.2),
        );

        vec![frame.into_geometry()]
    }
}

/// 避免未使用导入告警。
#[allow(dead_code)]
fn _size(_: Size) {}
