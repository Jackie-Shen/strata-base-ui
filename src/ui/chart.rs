//! 双线吞吐趋势与 PCIe 迷你趋势。曲线各自归一化，仅比较趋势。

use std::{cell::Cell, collections::VecDeque};

use iced::widget::canvas::{
    self, Action, Cache, Event, Frame, Geometry, LineCap, LineJoin, Path, Stroke, Text, gradient,
};
use iced::{Color, Point, Rectangle, Renderer, Theme};

use crate::{model::ThroughputSample, theme};

const GRID: Color = Color::from_rgba(1.0, 1.0, 1.0, 0.05);
const BASELINE: Color = Color::from_rgba(1.0, 1.0, 1.0, 0.10);

pub struct ThroughputChart<'a> {
    pub samples: &'a VecDeque<ThroughputSample>,
    pub revision: u64,
    pub available: bool,
    pub decode_label: &'static str,
    pub prefill_label: &'static str,
}

struct ThroughputPlot {
    area: Rectangle,
    step: f32,
    count: usize,
}

impl ThroughputPlot {
    fn new(bounds: Rectangle, count: usize) -> Self {
        let area = Rectangle {
            x: 6.0,
            y: 8.0,
            width: (bounds.width - 12.0).max(1.0),
            height: (bounds.height - 16.0).max(1.0),
        };
        Self {
            area,
            step: area.width / (count.max(2) - 1) as f32,
            count,
        }
    }

    fn x(&self, index: usize) -> f32 {
        self.area.x
            + if self.count == 1 {
                self.area.width
            } else {
                index as f32 * self.step
            }
    }

    fn sample_at(&self, x: f32) -> usize {
        ((x - self.area.x) / self.step)
            .round()
            .clamp(0.0, self.count.saturating_sub(1) as f32) as usize
    }

    fn points(
        &self,
        samples: &VecDeque<ThroughputSample>,
        value: impl Fn(&ThroughputSample) -> Option<f32>,
    ) -> Vec<Option<Point>> {
        let top = samples.iter().filter_map(&value).fold(0.001_f32, f32::max);
        samples
            .iter()
            .enumerate()
            .map(|(index, sample)| {
                value(sample).map(|rate| {
                    Point::new(
                        self.x(index),
                        self.area.y + (1.0 - rate / top) * self.area.height,
                    )
                })
            })
            .collect()
    }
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
        let plot = ThroughputPlot::new(bounds, self.samples.len());
        let next = self.hovered_sample(bounds, &plot, cursor);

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
        cursor: iced::mouse::Cursor,
    ) -> Vec<Geometry<Renderer>> {
        let plot = ThroughputPlot::new(bounds, self.samples.len());
        let area = plot.area;
        let decode_points = || plot.points(self.samples, |sample| sample.decode);
        let prefill_points = || plot.points(self.samples, |sample| sample.prefill);

        let background = state.geometry(renderer, bounds, self.revision, self.available, |frame| {
            for i in 0..=4 {
                let y = area.y + area.height * i as f32 / 4.0;
                frame.stroke(
                    &Path::line(Point::new(area.x, y), Point::new(area.x + area.width, y)),
                    Stroke::default()
                        .with_color(if i == 4 { BASELINE } else { GRID })
                        .with_width(1.0),
                );
            }
            if self.available {
                draw_throughput(frame, &decode_points(), area, theme::ACCENT);
                draw_throughput(frame, &prefill_points(), area, theme::BLUE);
            }
        });

        if let Some(index) = self.hovered_sample(bounds, &plot, cursor) {
            let mut frame = Frame::new(renderer, bounds.size());
            let decode_point = decode_points()[index];
            let prefill_point = prefill_points()[index];
            let cursor_x = plot.x(index);
            frame.stroke(
                &Path::line(
                    Point::new(cursor_x, area.y),
                    Point::new(cursor_x, area.y + area.height),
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

            let sample = self.samples[index];
            let label = match (sample.decode, sample.prefill) {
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
        if self.available {
            iced::mouse::Interaction::Crosshair
        } else {
            iced::mouse::Interaction::default()
        }
    }
}

impl ThroughputChart<'_> {
    fn hovered_sample(
        &self,
        bounds: Rectangle,
        plot: &ThroughputPlot,
        cursor: iced::mouse::Cursor,
    ) -> Option<usize> {
        if self.available {
            cursor
                .position_in(bounds)
                .map(|point| plot.sample_at(point.x))
        } else {
            None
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

fn draw_throughput(
    frame: &mut Frame<Renderer>,
    points: &[Option<Point>],
    area: Rectangle,
    color: Color,
) {
    for segment in points
        .split(Option::is_none)
        .filter(|segment| !segment.is_empty())
    {
        let segment: Vec<Point> = segment.iter().copied().flatten().collect();
        if segment.len() == 1 {
            frame.fill(&Path::circle(segment[0], 2.5), color);
        } else {
            draw_line(frame, &segment, area.y, area.y + area.height, color);
        }
    }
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

    draw_line(frame, &points, pad_y, pad_y + height, color);
    if let Some(last) = points.last() {
        frame.fill(&Path::circle(*last, 5.0), Color { a: 0.22, ..color });
        frame.fill(&Path::circle(*last, 2.5), color);
    }
}

fn draw_line(frame: &mut Frame<Renderer>, points: &[Point], top: f32, baseline: f32, color: Color) {
    if points.len() > 1 {
        let area = Path::new(|builder| {
            builder.move_to(Point::new(points[0].x, baseline));
            for point in points {
                builder.line_to(*point);
            }
            builder.line_to(Point::new(points[points.len() - 1].x, baseline));
            builder.close();
        });
        // 面积自上而下淡出：只提示趋势，不抢线条的读数。
        frame.fill(
            &area,
            gradient::Linear::new(Point::new(0.0, top), Point::new(0.0, baseline))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn throughput_lines_and_hover_share_sample_positions() {
        let samples = VecDeque::from([
            ThroughputSample {
                decode: None,
                prefill: Some(1200.0),
            },
            ThroughputSample {
                decode: Some(40.0),
                prefill: Some(1500.0),
            },
            ThroughputSample {
                decode: Some(55.0),
                prefill: None,
            },
        ]);

        for width in [140.0, 600.0] {
            let plot = ThroughputPlot::new(
                Rectangle {
                    width,
                    height: 140.0,
                    ..Rectangle::default()
                },
                samples.len(),
            );
            let decode = plot.points(&samples, |sample| sample.decode);
            let prefill = plot.points(&samples, |sample| sample.prefill);
            let x = plot.x(1);
            assert_eq!(plot.sample_at(x), 1);
            assert_eq!(decode[1].unwrap().x, x);
            assert_eq!(prefill[1].unwrap().x, x);
            assert!(decode[0].is_none());
            assert!(prefill[2].is_none());
        }
    }
}
