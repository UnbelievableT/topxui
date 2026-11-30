//! The same lines set by topxui and, as an HTML page, by Chromium: `scripts/compare-text.sh`
//! screenshots the page with Chrome, and a test compares topxui's frame with that screenshot.

use topxui::{Color, El, el, text};

pub const BG: Color = Color::rgb8(0xfa, 0xf9, 0xf6);
const INK: Color = Color::rgb8(0x1f, 0x1d, 0x1a);
/// TopxAI Desktop's `SYSTEM_FONT` (`ui/desktop/src/utils/appearancePreferences.ts`).
const SANS_CSS: &str = "-apple-system, BlinkMacSystemFont, 'SF Pro Text', 'Helvetica Neue', 'TopxAI Segoe Variable', 'Segoe UI', 'TopxAI PingFang', 'PingFang SC', 'Hiragino Sans GB', 'TopxAI YaHei', 'Microsoft YaHei', system-ui, sans-serif";
/// The desktop's `TopxAI PingFang` faces (`ui/desktop/src/styles/main.css`).
const PINGFANG_FACES: &str = "@font-face{font-family:'TopxAI PingFang';src:local('PingFang SC Light'),local('PingFangSC-Light');font-weight:1 349;unicode-range:U+2E80-2FDF,U+3000-303F,U+3040-30FF,U+3100-312F,U+3190-31FF,U+3400-4DBF,U+4E00-9FFF,U+F900-FAFF,U+FE30-FE4F,U+FF00-FFEF,U+20000-2FA1F}@font-face{font-family:'TopxAI PingFang';src:local('PingFang SC Regular'),local('PingFangSC-Regular');font-weight:350 499;unicode-range:U+2E80-2FDF,U+3000-303F,U+3040-30FF,U+3100-312F,U+3190-31FF,U+3400-4DBF,U+4E00-9FFF,U+F900-FAFF,U+FE30-FE4F,U+FF00-FFEF,U+20000-2FA1F}@font-face{font-family:'TopxAI PingFang';src:local('PingFang SC Medium'),local('PingFangSC-Medium');font-weight:500 599;unicode-range:U+2E80-2FDF,U+3000-303F,U+3040-30FF,U+3100-312F,U+3190-31FF,U+3400-4DBF,U+4E00-9FFF,U+F900-FAFF,U+FE30-FE4F,U+FF00-FFEF,U+20000-2FA1F}@font-face{font-family:'TopxAI PingFang';src:local('PingFang SC Semibold'),local('PingFangSC-Semibold');font-weight:600 1000;unicode-range:U+2E80-2FDF,U+3000-303F,U+3040-30FF,U+3100-312F,U+3190-31FF,U+3400-4DBF,U+4E00-9FFF,U+F900-FAFF,U+FE30-FE4F,U+FF00-FFEF,U+20000-2FA1F}";
const MONO_CSS: &str = "'SF Mono', Menlo, monospace";
pub const WIDTH: f32 = 640.0;

#[derive(Clone)]
struct Line {
    text: &'static str,
    size: f32,
    weight: f32,
    line_height: f32,
    mono: bool,
}

const fn line(text: &'static str, size: f32, weight: f32, line_height: f32, mono: bool) -> Line {
    Line {
        text,
        size,
        weight,
        line_height,
        mono,
    }
}

const LINES: &[Line] = &[
    line("TopxAI Desktop 设置与外观", 20.0, 600.0, 28.0, false),
    line(
        "The quick brown fox jumps over the lazy dog.",
        14.0,
        400.0,
        24.0,
        false,
    ),
    line(
        "Body 13px: Settings, Appearance, Models 你好，世界",
        13.0,
        400.0,
        20.0,
        false,
    ),
    line(
        "Small 12px label, medium weight 0123456789",
        12.0,
        500.0,
        16.0,
        false,
    ),
    line(
        "Button text 13px Medium · 发送消息",
        13.0,
        500.0,
        20.0,
        false,
    ),
    line(
        "fn main() { println!(\"hello\"); } // 13px mono",
        13.0,
        400.0,
        20.0,
        true,
    ),
    line("Heading 16px semibold 标题", 16.0, 600.0, 24.0, false),
    line(
        "Control text 450 控件文字保持常规",
        13.0,
        450.0,
        20.0,
        false,
    ),
    line("Label 550 中文用中等字重", 13.0, 550.0, 20.0, false),
];

/// `TEXT_SAMPLE=grid` sets one line per size and line height instead, for checking where
/// baselines land.
fn lines() -> Vec<Line> {
    if std::env::var("TEXT_SAMPLE").as_deref() == Ok("weights") {
        let weight = |w: f32| {
            std::env::var(format!("TEXT_WEIGHT_{w}"))
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(w)
        };
        return [
            300.0, 350.0, 400.0, 450.0, 500.0, 550.0, 600.0, 650.0, 700.0, 750.0, 800.0,
        ]
        .into_iter()
        .map(|w| line("Weight Label Hamburgefonstiv", 13.0, weight(w), 20.0, false))
        .collect();
    }
    if std::env::var("TEXT_SAMPLE").as_deref() != Ok("grid") {
        return LINES.to_vec();
    }
    let mut out = Vec::new();
    for size in [11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 18.0, 20.0, 24.0] {
        for extra in [2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0] {
            out.push(line("THE 0123", size, 400.0, size + extra, false));
        }
    }
    out
}

fn tops(lines: &[Line]) -> Vec<f32> {
    let mut y = 16.0;
    lines
        .iter()
        .map(|l| {
            let top = y;
            y += l.line_height + 8.0;
            top
        })
        .collect()
}

pub fn height() -> f32 {
    let lines = lines();
    tops(&lines).last().copied().unwrap_or(0.0) + lines.last().map_or(0.0, |l| l.line_height) + 16.0
}

pub fn view(_: &()) -> El<()> {
    let lines = lines();
    let tops = tops(&lines);
    el().w_full()
        .h_full()
        .fill(BG)
        .children(lines.into_iter().zip(tops).map(|(l, top)| {
            let t = text(l.text)
                .absolute(16.0, top)
                .font_size(l.size)
                .font_weight(l.weight)
                .line_height(l.line_height)
                .text_color(INK)
                .nowrap();
            if l.mono { t.font_family(MONO_CSS) } else { t }
        }))
}

pub fn html() -> String {
    let lines = lines();
    let mut body = String::new();
    for (l, top) in lines.iter().zip(tops(&lines)) {
        let family = if l.mono { MONO_CSS } else { SANS_CSS };
        body.push_str(&format!(
            "<div style=\"position:absolute;left:16px;top:{top}px;font-family:{family};font-size:{}px;font-weight:{};line-height:{}px;white-space:nowrap\">{}</div>\n",
            l.size,
            l.weight,
            l.line_height,
            l.text.replace('<', "&lt;")
        ));
    }
    format!(
        "<!doctype html><meta charset=utf-8><style>{PINGFANG_FACES}html,body{{margin:0;background:#faf9f6;color:#1f1d1a;-webkit-font-smoothing:antialiased;text-rendering:optimizeLegibility}}</style><body>\n{body}</body>\n"
    )
}
