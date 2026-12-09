//! 内联 SVG 图标。颜色固定为次级文字色，激活态由导航背景与文字表达。

/// Strata 标记：三条圆角横杠（上下窄、中间宽），中间用本 UI 的强调绿。
pub const LOGO: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48" fill="none"><rect x="11" y="9" width="26" height="7" rx="3.5" fill="#5F8074"/><rect x="5" y="20.5" width="38" height="7" rx="3.5" fill="#34C38F"/><rect x="11" y="32" width="26" height="7" rx="3.5" fill="#5F8074"/></svg>"##;

const MARK_OUTER: (u8, u8, u8) = (0x5F, 0x80, 0x74);
const MARK_ACCENT: (u8, u8, u8) = (0x34, 0xC3, 0x8F);

/// 与 `LOGO` 同一造型的位图（窗口/任务栏/托盘图标）。
pub fn mark_rgba(size: u32) -> Vec<u8> {
    // 设计稿 48×48：上窄、中宽、下窄。
    let bars = [
        (11.0, 9.0, 26.0, 7.0, 3.5, MARK_OUTER),
        (5.0, 20.5, 38.0, 7.0, 3.5, MARK_ACCENT),
        (11.0, 32.0, 26.0, 7.0, 3.5, MARK_OUTER),
    ];
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let samples = 4u32;
    let total = samples * samples;
    let scale = 48.0 / size as f32;

    for y in 0..size {
        for x in 0..size {
            let mut sums = [0u32; 3];
            let mut covered = 0u32;
            for sy in 0..samples {
                for sx in 0..samples {
                    let px = (x as f32 + (sx as f32 + 0.5) / samples as f32) * scale;
                    let py = (y as f32 + (sy as f32 + 0.5) / samples as f32) * scale;
                    if let Some((r, g, b)) = bars
                        .iter()
                        .rev()
                        .find(|(bx, by, bw, bh, br, _)| {
                            inside_round_rect(px, py, *bx, *by, *bw, *bh, *br)
                        })
                        .map(|bar| bar.5)
                    {
                        sums[0] += r as u32;
                        sums[1] += g as u32;
                        sums[2] += b as u32;
                        covered += 1;
                    }
                }
            }
            if covered > 0 {
                let index = ((y * size + x) * 4) as usize;
                rgba[index] = (sums[0] / covered) as u8;
                rgba[index + 1] = (sums[1] / covered) as u8;
                rgba[index + 2] = (sums[2] / covered) as u8;
                rgba[index + 3] = (255 * covered / total) as u8;
            }
        }
    }
    rgba
}

pub fn window_icon(size: u32) -> Option<iced::window::Icon> {
    iced::window::icon::from_rgba(mark_rgba(size), size, size).ok()
}

fn inside_round_rect(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> bool {
    if px < x || px > x + w || py < y || py > y + h {
        return false;
    }
    let cx = px.clamp(x + r, x + w - r);
    let cy = py.clamp(y + r, y + h - r);
    let dx = px - cx;
    let dy = py - cy;
    dx * dx + dy * dy <= r * r
}

pub const GRID: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#9BADBA" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"><path d="M3 3h7v7H3z M14 3h7v7h-7z M3 14h7v7H3z M14 14h7v7h-7z"/></svg>"##;

pub const LAYERS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#9BADBA" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"><path d="m3 8 9-5 9 5-9 5z M3 12l9 5 9-5 M3 16l9 5 9-5"/></svg>"##;

pub const CHIP: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#9BADBA" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"><path d="M6 6h12v12H6z M9 2v4 M15 2v4 M9 18v4 M15 18v4 M2 9h4 M2 15h4 M18 9h4 M18 15h4 M10 10h4v4h-4z"/></svg>"##;

pub const GEAR: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#9BADBA" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"><path d="m12 2 8 5v10l-8 5-8-5V7z M15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0"/></svg>"##;

pub const LOG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#9BADBA" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"><path d="M5 3h14v18H5z M8 8h8 M8 12h8 M8 16h5"/></svg>"##;

pub const COMPASS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#9BADBA" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"><path d="m3 18 6-12 4 8 3-5 5 9z"/></svg>"##;
