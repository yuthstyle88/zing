#![cfg_attr(target_family = "wasm", no_main)]
//! JetBrains/CLion-style IDE shell mock — pure GPUI, no Zed UI crates.
//!
//! โครงหน้าตาแบบในภาพ: title bar + activity bar ซ้าย + project panel +
//! editor มี tab/banner/โค้ด + AI chat panel ขวา + status bar ล่าง.
//!
//! เวอร์ชันขัดเงา: ใช้ไอคอน SVG จริงของ Zed (assets/icons), ฟอนต์ monospace
//! ในโซนโค้ด, เงา/disclosure/current-line highlight.
//!
//! รัน:  cargo run -p gpui --example ide_shell

use std::fs;
use std::path::PathBuf;

use anyhow::Result;
use gpui::{
    App, AssetSource, Bounds, Context, Div, SharedString, Window, WindowBounds, WindowOptions, div,
    prelude::*, px, rgb, size, svg,
};
use gpui_platform::application;

// ── พาเลตต์ธีมเข้มแบบ JetBrains (New UI dark) ─────────────────────────────
const BG_EDITOR: u32 = 0x1e1f22; // พื้น editor / window
const BG_PANEL: u32 = 0x2b2d30; // พื้น panel ทุกฝั่ง
const BG_ELEV: u32 = 0x393b40; // พื้นยกระดับ (input, tab active)
const BG_CURLINE: u32 = 0x26282e; // current line highlight
const BORDER: u32 = 0x1c1d20; // เส้นแบ่ง (เข้มกว่า panel เล็กน้อย)
const ACCENT: u32 = 0x3574f0; // น้ำเงิน JetBrains
const SEL_BG: u32 = 0x2e436e; // แถวที่เลือกในtree
const TEXT: u32 = 0xdfe1e5; // ข้อความหลัก
const TEXT_DIM: u32 = 0x868a91; // ข้อความจาง / line number
const ICON_DIM: u32 = 0x9aa0a6; // ไอคอนปกติ

// traffic-light
const TL_RED: u32 = 0xff5f57;
const TL_YEL: u32 = 0xfebc2e;
const TL_GRN: u32 = 0x28c840;

// warning banner
const WARN_BG: u32 = 0x3a2f1c;
const WARN_FG: u32 = 0xd9a343;

// run / git accents
const RUN_GRN: u32 = 0x5fb865;

// syntax
const SX_KEYWORD: u32 = 0xcf8e6d; // #ifndef/#define (ส้ม)
const SX_MACRO: u32 = 0xc77dbb; // ชื่อ macro (ม่วง)
const SX_STRING: u32 = 0x6aab73; // string (เขียว)
const SX_COMMENT: u32 = 0x7a7e85; // comment (เทา)
const SX_TYPE: u32 = 0x56a8f5; // type (ฟ้า)
const SX_NUM: u32 = 0x2aacb8; // number (ฟ้าอมเขียว)

const MONO: &str = "Menlo"; // ฟอนต์โซนโค้ด

// ── AssetSource: ชี้ไปที่ assets/ ของ Zed เพื่อโหลด SVG icon จริง ──────────
struct Assets {
    base: PathBuf,
}

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<std::borrow::Cow<'static, [u8]>>> {
        fs::read(self.base.join(path))
            .map(|data| Some(std::borrow::Cow::Owned(data)))
            .map_err(|err| err.into())
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        fs::read_dir(self.base.join(path))
            .map(|entries| {
                entries
                    .filter_map(|e| e.ok().and_then(|e| e.file_name().into_string().ok()))
                    .map(SharedString::from)
                    .collect()
            })
            .map_err(|err| err.into())
    }
}

struct IdeShell;

// ── helpers ───────────────────────────────────────────────────────────────

fn dot(color: u32, sz: f32) -> Div {
    div().size(px(sz)).rounded_full().bg(rgb(color))
}

/// ไอคอน SVG จริง ทินต์สีตาม text_color
fn icon(name: &str, sz: f32, color: u32) -> impl IntoElement {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(sz))
        .flex_none()
        .text_color(rgb(color))
}

fn span(text: &str, color: u32) -> Div {
    div().text_color(rgb(color)).child(text.to_owned())
}

/// ปุ่ม activity bar — มีแถบ accent ซ้าย + พื้นยกตอน active
fn nav_item(name: &str, active: bool) -> Div {
    let (bg, col) = if active {
        (BG_ELEV, ACCENT)
    } else {
        (BG_PANEL, ICON_DIM)
    };
    div()
        .relative()
        .size(px(38.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .bg(rgb(bg))
        .children(active.then(|| {
            div()
                .absolute()
                .left_0()
                .w(px(2.5))
                .h(px(18.))
                .rounded_full()
                .bg(rgb(ACCENT))
        }))
        .child(icon(name, 18., col))
}

/// แถวไฟล์/โฟลเดอร์ใน project tree
fn tree_row(label: &str, depth: f32, leading: &str, icon_color: u32, selected: bool) -> Div {
    let bg = if selected { SEL_BG } else { BG_PANEL };
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .h(px(24.))
        .pr_2()
        .rounded_sm()
        .bg(rgb(bg))
        .child(div().w(px(8. + depth * 14.))) // indent
        .child(icon(leading, 14., icon_color))
        .child(
            div()
                .ml_1()
                .text_sm()
                .text_color(rgb(TEXT))
                .child(label.to_owned()),
        )
}

/// แถวโค้ด: เลขบรรทัด + เนื้อหา (monospace, ไฮไลต์บรรทัดปัจจุบันได้)
fn code_row(num: u32, content: Div, current: bool) -> Div {
    let bg = if current { BG_CURLINE } else { BG_EDITOR };
    div()
        .flex()
        .flex_row()
        .gap_4()
        .h(px(21.))
        .items_center()
        .bg(rgb(bg))
        .child(
            div()
                .w(px(40.))
                .pr_2()
                .flex()
                .justify_end()
                .text_sm()
                .text_color(rgb(TEXT_DIM))
                .child(num.to_string()),
        )
        .child(content.text_sm())
}

/// row โค้ดที่เป็นชุด span (กัน boilerplate)
fn code(spans: Vec<Div>) -> Div {
    let mut row = div().flex().flex_row().gap_2();
    for s in spans {
        row = row.child(s);
    }
    row
}

/// tab ของ editor
fn editor_tab(label: &str, active: bool) -> Div {
    let (bg, fg) = if active {
        (BG_EDITOR, TEXT)
    } else {
        (BG_PANEL, TEXT_DIM)
    };
    let base = div()
        .relative()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .h(px(35.))
        .px_3()
        .bg(rgb(bg))
        .child(icon("file_code", 14., SX_TYPE))
        .child(div().text_sm().text_color(rgb(fg)).child(label.to_owned()))
        .child(icon("close", 12., TEXT_DIM));
    if active {
        base.child(
            div()
                .absolute()
                .left_0()
                .w_full()
                .h(px(2.))
                .bg(rgb(ACCENT)),
        )
    } else {
        base
    }
}

impl Render for IdeShell {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(BG_EDITOR))
            .text_color(rgb(TEXT))
            // ── TITLE BAR ──────────────────────────────────────────────
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_4()
                    .h(px(38.))
                    .px_4()
                    .bg(rgb(BG_PANEL))
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .child(dot(TL_RED, 12.))
                            .child(dot(TL_YEL, 12.))
                            .child(dot(TL_GRN, 12.)),
                    )
                    .child(span("walter-controllers", TEXT))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(icon("git_branch", 14., ICON_DIM))
                            .child(span("main", TEXT_DIM)),
                    )
                    .child(div().flex_1())
                    .child(span("Add Configuration", TEXT_DIM))
                    .child(icon("chevron_down", 14., TEXT_DIM))
                    .child(icon("play_filled", 16., RUN_GRN))
                    .child(icon("debug", 16., ICON_DIM))
                    .child(icon("ellipsis", 16., ICON_DIM))
                    .child(icon("ai_zed", 17., ACCENT))
                    .child(icon("settings", 16., ICON_DIM)),
            )
            // ── BODY ───────────────────────────────────────────────────
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    // activity bar
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_1()
                            .w(px(50.))
                            .h_full()
                            .py_2()
                            .px_1()
                            .bg(rgb(BG_PANEL))
                            .border_r_1()
                            .border_color(rgb(BORDER))
                            .child(nav_item("file_tree", true))
                            .child(nav_item("git_branch", false))
                            .child(nav_item("magnifying_glass", false))
                            .child(nav_item("list_tree", false))
                            .child(div().flex_1())
                            .child(nav_item("sparkle", false))
                            .child(nav_item("settings", false)),
                    )
                    // project panel
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .w(px(232.))
                            .h_full()
                            .bg(rgb(BG_PANEL))
                            .border_r_1()
                            .border_color(rgb(BORDER))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .px_3()
                                    .h(px(35.))
                                    .child(span("Project Files", TEXT_DIM))
                                    .child(icon("chevron_down", 13., TEXT_DIM)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_px()
                                    .px_2()
                                    .child(tree_row(
                                        "walter-controllers",
                                        0.,
                                        "chevron_down",
                                        TEXT_DIM,
                                        false,
                                    ))
                                    .child(tree_row(".idea", 1., "folder", 0xe2b93b, false))
                                    .child(tree_row("main", 1., "chevron_down", TEXT_DIM, false))
                                    .child(tree_row(
                                        "CMakeLists.txt",
                                        2.,
                                        "file",
                                        SX_STRING,
                                        false,
                                    ))
                                    .child(tree_row(
                                        "water-controlers.c",
                                        2.,
                                        "file_code",
                                        SX_TYPE,
                                        true,
                                    ))
                                    .child(tree_row("sdkconfig", 1., "file", TEXT_DIM, false))
                                    .child(tree_row(
                                        "Extensions",
                                        0.,
                                        "chevron_right",
                                        TEXT_DIM,
                                        false,
                                    )),
                            ),
                    )
                    // editor
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .h_full()
                            .min_w_0()
                            .bg(rgb(BG_EDITOR))
                            // tab bar
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .h(px(35.))
                                    .bg(rgb(BG_PANEL))
                                    .border_b_1()
                                    .border_color(rgb(BORDER))
                                    .child(editor_tab("CMakeLists.txt", false))
                                    .child(editor_tab("water-controlers.c", true)),
                            )
                            // warning banner
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .h(px(30.))
                                    .px_4()
                                    .bg(rgb(WARN_BG))
                                    .child(icon("warning", 14., WARN_FG))
                                    .child(span(
                                        "This file does not belong to any project target",
                                        WARN_FG,
                                    ))
                                    .child(div().flex_1())
                                    .child(span("Fix…", ACCENT))
                                    .child(icon("close", 13., WARN_FG)),
                            )
                            // code (monospace)
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .pt_2()
                                    .font_family(MONO)
                                    .child(code_row(
                                        21,
                                        code(vec![
                                            span("#ifndef", SX_KEYWORD),
                                            span("WIFI_PASS", SX_MACRO),
                                        ]),
                                        false,
                                    ))
                                    .child(code_row(
                                        22,
                                        code(vec![
                                            span("#define", SX_KEYWORD),
                                            span("WIFI_PASS", SX_MACRO),
                                            span("\"25192517\"", SX_STRING),
                                        ]),
                                        false,
                                    ))
                                    .child(code_row(
                                        23,
                                        code(vec![
                                            span("#endif", SX_KEYWORD),
                                            span("// #ifndef WIFI_PASS", SX_COMMENT),
                                        ]),
                                        true, // current line
                                    ))
                                    .child(code_row(24, div(), false))
                                    .child(code_row(
                                        25,
                                        code(vec![
                                            span("#ifndef", SX_KEYWORD),
                                            span("VALVE_AUTH_TOKEN", SX_MACRO),
                                        ]),
                                        false,
                                    ))
                                    .child(code_row(
                                        26,
                                        span("// Shared secret token for the valve gateway", SX_COMMENT),
                                        false,
                                    ))
                                    .child(code_row(
                                        27,
                                        code(vec![
                                            span("#define", SX_KEYWORD),
                                            span("VALVE_GPIO", SX_MACRO),
                                            span("GPIO_NUM_2", SX_TYPE),
                                        ]),
                                        false,
                                    ))
                                    .child(code_row(
                                        28,
                                        code(vec![
                                            span("#define", SX_KEYWORD),
                                            span("INTERVAL_MINUTES", SX_MACRO),
                                            span("5", SX_NUM),
                                        ]),
                                        false,
                                    ))
                                    .child(code_row(
                                        29,
                                        code(vec![
                                            span("static const char", SX_TYPE),
                                            span("*TAG", TEXT),
                                            span("=", TEXT),
                                            span("\"VALVE_CTRL\"", SX_STRING),
                                        ]),
                                        false,
                                    )),
                            ),
                    )
                    // AI chat panel
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .w(px(360.))
                            .h_full()
                            .bg(rgb(BG_PANEL))
                            .border_l_1()
                            .border_color(rgb(BORDER))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .h(px(35.))
                                    .px_4()
                                    .border_b_1()
                                    .border_color(rgb(BORDER))
                                    .child(icon("sparkle", 15., ACCENT))
                                    .child(span("AI Chat", TEXT))
                                    .child(div().flex_1())
                                    .child(icon("plus", 14., ICON_DIM))
                                    .child(span("New Chat", ACCENT)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(span("Ask anything about your code", TEXT_DIM)),
                            )
                            // input box (มีเงา)
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    .m_3()
                                    .p_3()
                                    .rounded_lg()
                                    .bg(rgb(BG_ELEV))
                                    .border_1()
                                    .border_color(rgb(ACCENT))
                                    .shadow_sm()
                                    .child(span("Type your task, use @ to add files…", TEXT_DIM))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(icon("sparkle", 13., WARN_FG))
                                            .child(span("Claude Agent", TEXT))
                                            .child(icon("chevron_down", 12., TEXT_DIM))
                                            .child(div().flex_1())
                                            .child(span("Bypass Permissions", TEXT_DIM)),
                                    ),
                            ),
                    ),
            )
            // ── STATUS BAR ─────────────────────────────────────────────
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_4()
                    .h(px(26.))
                    .px_4()
                    .bg(rgb(BG_PANEL))
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(span("walter-controllers", TEXT_DIM))
                            .child(icon("chevron_right", 11., TEXT_DIM))
                            .child(span("main", TEXT_DIM))
                            .child(icon("chevron_right", 11., TEXT_DIM))
                            .child(span("water-controlers.c", TEXT_DIM)),
                    )
                    .child(div().flex_1())
                    .child(span(".clang-tidy", TEXT_DIM))
                    .child(span("23:7", TEXT_DIM))
                    .child(span("LF", TEXT_DIM))
                    .child(span("UTF-8", TEXT_DIM))
                    .child(span("4 spaces", TEXT_DIM)),
            )
    }
}

fn run_example() {
    application()
        .with_assets(Assets {
            // crates/gpui/../../assets  →  zed-study/assets
            base: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets"),
        })
        .run(|cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(1360.), px(860.)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                |_, cx| cx.new(|_| IdeShell),
            )
            .unwrap();
            cx.activate(true);
        });
}

#[cfg(not(target_family = "wasm"))]
fn main() {
    run_example();
}

#[cfg(target_family = "wasm")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start() {
    gpui_platform::web_init();
    run_example();
}
