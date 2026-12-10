//! 双线吞吐趋势与 PCIe 迷你趋势。曲线各自归一化，仅比较趋势。

use std::{cell::Cell, collections::VecDeque};

use iced::widget::canvas::{
    self, Action, Cache, Event, Frame, Geometry, LineCap, LineJoin, Path, Stroke, Text, gradient,
};
use iced::{Color, Point, Rectangle, Renderer, Theme};

use crate::theme;

const GRID: Color = Color::from_rgba(1.0, 1.0, 1.0, 0.05);
const BASELINE: Color = Color::from_rgba(1.0, 1.0, 1.0, 0.10);

pub struct ThroughputChart<'a> {
    pub decode: &'a VecDeque<f32>,
    pub prefill: &'a VecDeque<f32>,
    pub revision: u64,
    pub live: bool,
    pub decode_label: &'static str,
    pub prefill_label: &'static str,
}

#[derive(Default)]
pub struct ChartState {
    cache: Cache,
    revision: Cell<Option<(u64, bool)>>,
    hovered: Option<usize>,
}

impl ChartState {
    fn geometry(
        &self,
        renderer: &Renderer,
        bounds: Rectangle,
        revision: u64,
        live: bool,
        draw: impl FnOnce(&mut Frame<Renderer>),
    ) -> Geometry<Renderer> {
        let key = Some((revision, live));
        if self.revision.replace(key) != key {
            self.cache.clear();
        }
        self.cache.draw(renderer, bounds.size(), draw)
    }
}

impl canvas::Program<crate::app::Message, Theme, Renderer> for ThroughputChart<'_> {
    type State = ChartState;

    fn update(
        &self,
        state: &mut Self::State,
        _event: &Event,
        bounds: Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> Option<Action<crate::app::Message>> {
        let count = self.decode.len().max(self.prefill.len());
        let next = if self.live && count > 0 {
            cursor.position_in(bounds).map(|point| {
                let ratio = (point.x / bounds.width.max(1.0)).clamp(0.0, 1.0);
                (ratio * (count - 1) as f32).round() as usize
            })
        } else {
            None
        };

        if state.hovered != next {
            state.hovered = next;
            Some(Action::request_redraw())
        } else {
            None
        }
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<Geometry<Renderer>> {
        let pad_x = 2.0;
        let pad_y = 8.0;
        let width = (bounds.width - pad_x * 2.0).max(1.0);
        let height = (bounds.height - pad_y * 2.0).max(1.0);

        let background = state.geometry(renderer, bounds, self.revision, self.live, |frame| {
            for i in 0..=4 {
                let y = bounds.height * i as f32 / 4.0;
                frame.stroke(
                    &Path::line(Point::new(0.0, y), Point::new(bounds.width, y)),
                    Stroke::default()
                        .with_color(if i == 4 { BASELINE } else { GRID })
                        .with_width(1.0),
                );
            }
            if self.live {
                draw_series(
                    frame,
                    self.decode,
                    width,
                    height,
                    pad_x,
                    pad_y,
                    theme::ACCENT,
                );
                draw_series(
                    frame,
                    self.prefill,
                    width,
                    height,
                    pad_x,
                    pad_y,
                    theme::BLUE,
                );
            }
        });

        if let Some(index) = state.hovered
            && self.live
        {
            let mut frame = Frame::new(renderer, bounds.size());
            let decode_point = sample_point(self.decode, index, width, height, pad_x, pad_y);
            let prefill_point = sample_point(self.prefill, index, width, height, pad_x, pad_y);
            let cursor_x = decode_point
                .or(prefill_point)
                .map(|point| point.x)
                .unwrap_or(pad_x);
            frame.stroke(
                &Path::line(
                    Point::new(cursor_x, pad_y),
                    Point::new(cursor_x, pad_y + height),
                ),
                Stroke::default()
                    .with_color(Color::from_rgba(1.0, 1.0, 1.0, 0.28))
                    .with_width(1.0),
            );
            for (point, color) in [(decode_point, theme::ACCENT), (prefill_point, theme::BLUE)] {
                if let Some(point) = point {
                    frame.fill(&Path::circle(point, 5.5), Color { a: 0.22, ..color });
                    frame.fill(&Path::circle(point, 2.8), color);
                }
            }

            let decode = self.decode.get(index).copied();
            let prefill = self.prefill.get(index).copied();
            let label = match (decode, prefill) {
                (Some(decode), Some(prefill)) => format!(
                    "{} {decode:.1} · {} {prefill:.0} tok/s",
                    self.decode_label, self.prefill_label
                ),
                (Some(decode), None) => format!("{} {decode:.1} tok/s", self.decode_label),
                (None, Some(prefill)) => format!("{} {prefill:.0} tok/s", self.prefill_label),
                (None, None) => String::new(),
            };
            draw_tooltip(&mut frame, &label, cursor_x, bounds.width);
            return vec![background, frame.into_geometry()];
        }

        vec![background]
    }

    fn mouse_interaction(
        &self,
        _state: &Self::State,
        _bounds: Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> iced::mouse::Interaction {
        if self.live {
            iced::mouse::Interaction::Crosshair
        } else {
            iced::mouse::Interaction::default()
        }
    }
}

/// 悬停读数：跟随十字线的小浮层，靠近右缘时自动翻到左侧。
fn draw_tooltip(frame: &mut Frame<Renderer>, label: &str, cursor_x: f32, bounds_width: f32) {
    if label.is_empty() {
        return;
    }

    let size = 10.0_f32;
    let text_width: f32 = label
        .chars()
        .map(|ch| if ch.is_ascii() { size * 0.6 } else { size })
        .sum();
    let box_width = text_width + 16.0;
    let box_height = 20.0;
    let x = if cursor_x + 10.0 + box_width > bounds_width {
        (cursor_x - 10.0 - box_width).max(0.0)
    } else {
        cursor_x + 10.0
    };

    frame.fill(
        &Path::rounded_rectangle(
            Point::new(x, 0.0),
            iced::Size::new(box_width, box_height),
            6.0.into(),
        ),
        Color::from_rgba(0.10, 0.14, 0.17, 0.92),
    );
    frame.stroke(
        &Path::rounded_rectangle(
            Point::new(x, 0.0),
            iced::Size::new(box_width, box_height),
            6.0.into(),
        ),
        Stroke::default()
            .with_color(Color::from_rgb8(0x3D, 0x4C, 0x59))
            .with_width(1.0),
    );
    frame.fill_text(Text {
        content: label.to_owned(),
        position: Point::new(x + 8.0, 4.0),
        color: theme::TEXT,
        size: size.into(),
        font: crate::fonts::mono(),
        ..Text::default()
    });
}

fn sample_point(
    values: &VecDeque<f32>,
    index: usize,
    width: f32,
    height: f32,
    pad_x: f32,
    pad_y: f32,
) -> Option<Point> {
    let value = *values.get(index)?;
    let max = values.iter().copied().fold(f32::MIN, f32::max).max(0.001);
    let min = values.iter().copied().fold(f32::MAX, f32::min);
    let span = (max - min).max(0.001);
    let step = width / (values.len().max(2) - 1) as f32;
    Some(Point::new(
        pad_x + index as f32 * step,
        pad_y + (1.0 - (value - min) / span) * height,
    ))
}

fn draw_series(
    frame: &mut Frame<Renderer>,
    values: &VecDeque<f32>,
    width: f32,
    height: f32,
    pad_x: f32,
    pad_y: f32,
    color: Color,
) {
    if values.is_empty() {
        return;
    }
    let max = values.iter().copied().fold(f32::MIN, f32::max).max(0.001);
    let min = values.iter().copied().fold(f32::MAX, f32::min);
    let span = (max - min).max(0.001);
    let step = width / (values.len().max(2) - 1) as f32;
    let points: Vec<Point> = values
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let x = pad_x + index as f32 * step;
            let normalized = (value - min) / span;
            Point::new(x, pad_y + (1.0 - normalized) * height)
        })
        .collect();

    if points.len() > 1 {
        let baseline = pad_y + height;
        let area = Path::new(|builder| {
            builder.move_to(Point::new(points[0].x, baseline));
            for point in &points {
                builder.line_to(*point);
            }
            builder.line_to(Point::new(points[points.len() - 1].x, baseline));
            builder.close();
        });
        // 面积自上而下淡出：只提示趋势，不抢线条的读数。
        frame.fill(
            &area,
            gradient::Linear::new(Point::new(0.0, pad_y), Point::new(0.0, baseline))
                .add_stop(0.0, Color { a: 0.24, ..color })
                .add_stop(1.0, Color { a: 0.0, ..color }),
        );
    }

    let path = Path::new(|builder| {
        for (index, point) in points.iter().enumerate() {
            if index == 0 {
                builder.move_to(*point);
            } else {
                builder.line_to(*point);
            }
        }
    });

    frame.stroke(
        &path,
        Stroke::default()
            .with_color(color)
            .with_width(1.8)
            .with_line_cap(LineCap::Round)
            .with_line_join(LineJoin::Round),
    );
    if let Some(last) = points.last() {
        frame.fill(&Path::circle(*last, 5.0), Color { a: 0.22, ..color });
        frame.fill(&Path::circle(*last, 2.5), color);
    }
}

/// 不定进度条：一条固定宽度的亮色段从左到右循环滑过轨道（跑马灯），
/// 不会来回伸缩。`phase` 取 0..1，由调用方按时间推进。
pub struct MarqueeBar {
    pub phase: f32,
    pub color: Color,
}

impl canvas::Program<crate::app::Message, Theme, Renderer> for MarqueeBar {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<Geometry<Renderer>> {
        let width = bounds.width.max(1.0);
        let height = bounds.height.max(1.0);
        let radius = (height / 2.0).into();

        // 亮段宽度约占轨道的四分之一，两端留出最小的可辨识宽度。
        let span = (width * 0.26).clamp(48.0_f32.min(width), 140.0_f32.min(width));
        let phase = self.phase.rem_euclid(1.0);
        // 从完全滑出左侧到完全滑出右侧，循环衔接。
        let x = phase * (width + span) - span;

        let mut frame = Frame::new(renderer, bounds.size());
        frame.fill(
            &Path::rounded_rectangle(Point::new(0.0, 0.0), iced::Size::new(width, height), radius),
            theme::TRACK,
        );
        frame.fill(
            &Path::rounded_rectangle(Point::new(x, 0.0), iced::Size::new(span, height), radius),
            self.color,
        );

        vec![frame.into_geometry()]
    }
}

pub struct SparkChart<'a> {
    pub values: &'a VecDeque<f32>,
    pub revision: u64,
    pub live: bool,
}

impl canvas::Program<crate::app::Message, Theme, Renderer> for SparkChart<'_> {
    type State = ChartState;

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<Geometry<Renderer>> {
        if !self.live || self.values.is_empty() {
            return Vec::new();
        }

        vec![
            state.geometry(renderer, bounds, self.revision, self.live, |frame| {
                draw_series(
                    frame,
                    self.values,
                    (bounds.width - 4.0).max(1.0),
                    (bounds.height - 4.0).max(1.0),
                    2.0,
                    2.0,
                    theme::BLUE,
                );
            }),
        ]
    }
}
