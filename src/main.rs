use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1150.0, 740.0])
            .with_min_inner_size([800.0, 500.0])
            .with_title("Disk Space & App Analyzer (Rust Native GUI)"),
        ..Default::default()
    };

    eframe::run_native(
        "Disk Space & App Analyzer",
        options,
        Box::new(|cc| {
            setup_japanese_font(&cc.egui_ctx);
            Ok(Box::new(DiskAnalyzerApp::new()))
        }),
    )
}

/// OS標準の日本語フォントを自動検出してeguiに適用する（文字化け防止）
fn setup_japanese_font(ctx: &egui::Context) {
    let font_candidates = [
        // Windows
        "C:\\Windows\\Fonts\\meiryo.ttc",
        "C:\\Windows\\Fonts\\YuGothM.ttc",
        "C:\\Windows\\Fonts\\msgothic.ttc",
        // macOS
        "/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc",
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        "/Library/Fonts/Arial Unicode.ttf",
        // Linux
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
    ];

    for path in font_candidates {
        if let Ok(font_data) = fs::read(path) {
            let mut fonts = egui::FontDefinitions::default();
            fonts
                .font_data
                .insert("jp_font".to_owned(), egui::FontData::from_owned(font_data));
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "jp_font".to_owned());
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .push("jp_font".to_owned());
            ctx.set_fonts(fonts);
            break;
        }
    }
}

#[derive(Clone)]
struct TreeNode {
    name: String,
    is_dir: bool,
    size: u64,
    app_type: Option<String>,
    children: Vec<TreeNode>,
}

#[derive(Clone, Default)]
struct ExtStat {
    total_size: u64,
    by_folder: HashMap<String, u64>,
}

struct ScanResult {
    root_path: PathBuf,
    root_node: TreeNode,
    ext_list: Vec<(String, ExtStat)>,
}

struct DiskAnalyzerApp {
    scan_result: Option<ScanResult>,
    /// 現在表示している階層のインデックス経路
    nav_path: Vec<usize>,
    /// バックグラウンドスキャン受信チャネル
    rx: Option<Receiver<ScanResult>>,
    is_scanning: bool,
    selected_ext: Option<String>,
}

impl DiskAnalyzerApp {
    fn new() -> Self {
        let mut app = Self {
            scan_result: None,
            nav_path: Vec::new(),
            rx: None,
            is_scanning: false,
            selected_ext: None,
        };
        // 起動時にカレントディレクトリを自動スキャン
        if let Ok(cwd) = std::env::current_dir() {
            app.start_scan(cwd);
        }
        app
    }

    fn start_scan(&mut self, path: PathBuf) {
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.is_scanning = true;
        self.nav_path.clear();
        self.selected_ext = None;

        thread::spawn(move || {
            let mut ext_stats: HashMap<String, ExtStat> = HashMap::new();
            let root_node = build_tree(&path, Path::new(""), &mut ext_stats);
            let mut ext_list: Vec<(String, ExtStat)> = ext_stats.into_iter().collect();
            ext_list.sort_by(|a, b| b.1.total_size.cmp(&a.1.total_size));

            let _ = tx.send(ScanResult {
                root_path: path,
                root_node,
                ext_list,
            });
        });
    }

    /// 現在のナビゲーションパスに対応するノードを取得
    fn current_node<'a>(&self, root: &'a TreeNode) -> &'a TreeNode {
        let mut node = root;
        for &idx in &self.nav_path {
            if let Some(child) = node.children.get(idx) {
                node = child;
            } else {
                break;
            }
        }
        node
    }
}

impl eframe::App for DiskAnalyzerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // バックグラウンドスキャンの完了確認
        if let Some(rx) = &self.rx {
            if let Ok(result) = rx.try_recv() {
                self.scan_result = Some(result);
                self.is_scanning = false;
                self.rx = None;
            } else {
                ctx.request_repaint(); // スキャン中はアニメーション更新
            }
        }

        // 上部ツールバー
        egui::TopBottomPanel::top("top_panel").show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.heading("📊 Disk & App Analyzer");
                ui.separator();

                if ui
                    .add_enabled(!self.is_scanning, egui::Button::new("📁 フォルダを選択..."))
                    .clicked()
                {
                    if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                        self.start_scan(folder);
                    }
                }

                if self.is_scanning {
                    ui.spinner();
                    ui.label("スキャン中...");
                } else if let Some(ref res) = self.scan_result {
                    ui.label(format!(
                        "対象: {}  |  総容量: {}",
                        res.root_path.display(),
                        format_size(res.root_node.size)
                    ));
                }
            });
            ui.add_space(6.0);
        });

        // メイン画面
        egui::CentralPanel::default().show(ctx, |ui| {
            let Some(res) = self.scan_result.clone() else {
                ui.centered_and_justified(|ui| {
                    ui.label("「フォルダを選択...」から解析したいフォルダを選んでください");
                });
                return;
            };

            // パンくずリスト（階層ナビゲーション）
            ui.horizontal(|ui| {
                if ui.button("🏠 ルート").clicked() {
                    self.nav_path.clear();
                }
                let mut temp_node = &res.root_node;
                let mut clicked_depth: Option<usize> = None;

                for (depth, &idx) in self.nav_path.iter().enumerate() {
                    if let Some(child) = temp_node.children.get(idx) {
                        ui.label(">");
                        if ui.button(&child.name).clicked() {
                            clicked_depth = Some(depth + 1);
                        }
                        temp_node = child;
                    }
                }
                if let Some(new_len) = clicked_depth {
                    self.nav_path.truncate(new_len);
                }
            });
            ui.separator();

            // 2カラム分割（左: ツリーマップグラフィック / 右: フォルダ一覧 & 拡張子グラフ）
            ui.columns(2, |columns| {
                // === 左カラム: インタラクティブ・ツリーマップ ===
                columns[0].horizontal(|ui| {
                    ui.strong("🗂 容量マップ (クリックでフォルダ内へ移動)");
                    if !self.nav_path.is_empty() && ui.small_button("⬆ 上の階層へ").clicked()
                    {
                        self.nav_path.pop();
                    }
                });
                columns[0].add_space(4.0);

                let current = self.current_node(&res.root_node);
                let avail = columns[0].available_size();
                let map_rect = egui::Rect::from_min_size(
                    columns[0].cursor().min,
                    egui::vec2(avail.x, avail.y.max(300.0)),
                );

                if let Some(clicked_idx) = draw_treemap(&mut columns[0], map_rect, current) {
                    self.nav_path.push(clicked_idx);
                }

                // === 右カラム: 上段にフォルダ・アプリ一覧 / 下段に拡張子グラフ ===
                let right_height = columns[1].available_height();

                // 上段: 現在の階層のフォルダ・アプリ一覧
                columns[1].strong(format!(
                    "📦 内訳一覧: {} ({})",
                    current.name,
                    format_size(current.size)
                ));
                egui::ScrollArea::vertical()
                    .id_salt("dir_list_scroll")
                    .max_height(right_height * 0.46)
                    .show(&mut columns[1], |ui| {
                        let mut next_nav: Option<usize> = None;
                        for (idx, child) in current.children.iter().enumerate() {
                            let ratio = if current.size > 0 {
                                child.size as f32 / current.size as f32
                            } else {
                                0.0
                            };

                            ui.horizontal(|ui| {
                                let icon = if child.is_dir { "📁" } else { "📄" };
                                let label_text = format!("{} {}", icon, child.name);

                                if child.is_dir {
                                    if ui.link(&label_text).clicked() {
                                        next_nav = Some(idx);
                                    }
                                } else {
                                    ui.label(&label_text);
                                }

                                // アプリ識別バッジの描画
                                if let Some(ref app) = child.app_type {
                                    ui.colored_label(
                                        egui::Color32::from_rgb(100, 210, 255),
                                        format!("[{}]", app),
                                    );
                                }

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(format!(
                                            "{} ({:.1}%)",
                                            format_size(child.size),
                                            ratio * 100.0
                                        ));
                                    },
                                );
                            });

                            // 容量割合のミニバー
                            ui.add(egui::ProgressBar::new(ratio).desired_height(4.0));
                        }
                        if let Some(idx) = next_nav {
                            self.nav_path.push(idx);
                        }
                    });

                columns[1].separator();

                // 下段: 拡張子別 容量割合 & 主な含有フォルダ
                columns[1].horizontal(|ui| {
                    ui.strong("🧩 拡張子別 容量割合 & 含有フォルダ");
                    if self.selected_ext.is_some() && ui.small_button("選択解除").clicked() {
                        self.selected_ext = None;
                    }
                });

                egui::ScrollArea::vertical()
                    .id_salt("ext_list_scroll")
                    .show(&mut columns[1], |ui| {
                        let total = res.root_node.size.max(1) as f32;
                        for (ext, stat) in res.ext_list.iter().take(25) {
                            let ratio = stat.total_size as f32 / total;
                            let is_selected = self.selected_ext.as_deref() == Some(ext.as_str());

                            let frame = if is_selected {
                                egui::Frame::group(ui.style())
                                    .fill(egui::Color32::from_rgb(45, 55, 75))
                            } else {
                                egui::Frame::none().inner_margin(2.0)
                            };

                            frame.show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    if ui.selectable_label(is_selected, ext).clicked() {
                                        self.selected_ext =
                                            if is_selected { None } else { Some(ext.clone()) };
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(format!(
                                                "{} ({:.1}%)",
                                                format_size(stat.total_size),
                                                ratio * 100.0
                                            ));
                                        },
                                    );
                                });

                                ui.add(egui::ProgressBar::new(ratio).desired_height(6.0));

                                // この拡張子を多く含む上位2フォルダを表示
                                let mut folders: Vec<(&String, &u64)> =
                                    stat.by_folder.iter().collect();
                                folders.sort_by(|a, b| b.1.cmp(a.1));

                                let top_str: Vec<String> = folders
                                    .iter()
                                    .take(2)
                                    .map(|(f_path, &f_size)| {
                                        format!("{} ({})", f_path, format_size(f_size))
                                    })
                                    .collect();

                                ui.small(format!("  └ 主な場所: {}", top_str.join(", ")));
                            });
                            ui.add_space(4.0);
                        }
                    });
            });
        });
    }
}

/// Slice-and-Dice方式で面積比例ツリーマップを描画し、クリックされた子インデックスを返す
fn draw_treemap(ui: &mut egui::Ui, rect: egui::Rect, node: &TreeNode) -> Option<usize> {
    let (_response, painter) = ui.allocate_painter(rect.size(), egui::Sense::hover());
    painter.rect_filled(rect, 4.0, egui::Color32::from_rgb(28, 30, 36));

    if node.children.is_empty() || node.size == 0 {
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "空のフォルダ",
            egui::FontId::proportional(16.0),
            egui::Color32::GRAY,
        );
        return None;
    }

    let palette = [
        egui::Color32::from_rgb(56, 118, 180),
        egui::Color32::from_rgb(46, 150, 120),
        egui::Color32::from_rgb(185, 110, 50),
        egui::Color32::from_rgb(145, 85, 175),
        egui::Color32::from_rgb(185, 70, 85),
        egui::Color32::from_rgb(70, 155, 175),
        egui::Color32::from_rgb(155, 145, 55),
    ];

    let mut clicked_idx: Option<usize> = None;
    let mut rem_rect = rect.shrink(3.0);
    let mut rem_size = node.size;

    for (idx, child) in node.children.iter().enumerate() {
        if child.size == 0 || rem_rect.width() < 2.0 || rem_rect.height() < 2.0 {
            break;
        }

        let fraction = (child.size as f32 / rem_size.max(1) as f32).clamp(0.0, 1.0);
        let horizontal_split = rem_rect.width() >= rem_rect.height();

        let item_rect = if horizontal_split {
            let w = rem_rect.width() * fraction;
            let r = egui::Rect::from_min_size(rem_rect.min, egui::vec2(w, rem_rect.height()));
            rem_rect.min.x += w;
            r
        } else {
            let h = rem_rect.height() * fraction;
            let r = egui::Rect::from_min_size(rem_rect.min, egui::vec2(rem_rect.width(), h));
            rem_rect.min.y += h;
            r
        };

        rem_size = rem_size.saturating_sub(child.size);

        let draw_rect = item_rect.shrink(1.5);
        if draw_rect.width() < 1.5 || draw_rect.height() < 1.5 {
            continue;
        }

        let mut base_color = if child.app_type.is_some() {
            egui::Color32::from_rgb(45, 135, 185) // アプリ識別されたフォルダは強調色
        } else if child.is_dir {
            palette[idx % palette.len()]
        } else {
            egui::Color32::from_rgb(75, 80, 92) // 通常ファイルは落ち着いたグレー系
        };

        let id = ui.make_persistent_id(("treemap_item", idx, &child.name));
        let item_resp = ui.interact(draw_rect, id, egui::Sense::click());

        if item_resp.hovered() {
            base_color = base_color.linear_multiply(1.25);
        }

        painter.rect_filled(draw_rect, 3.0, base_color);
        painter.rect_stroke(
            draw_rect,
            3.0,
            egui::Stroke::new(1.0, egui::Color32::from_black_alpha(90)),
        );

        // ブロックが十分大きければラベルを描画
        if draw_rect.width() > 55.0 && draw_rect.height() > 26.0 {
            let app_tag = child
                .app_type
                .as_ref()
                .map(|a| format!("\n<{}>", a))
                .unwrap_or_default();
            let text = format!("{}\n{}{}", child.name, format_size(child.size), app_tag);
            painter.with_clip_rect(draw_rect.shrink(4.0)).text(
                draw_rect.min + egui::vec2(6.0, 5.0),
                egui::Align2::LEFT_TOP,
                text,
                egui::FontId::proportional(12.5),
                egui::Color32::WHITE,
            );
        }

        // ホバー時のツールチップ詳細表示
        item_resp.on_hover_ui(|ui| {
            ui.strong(&child.name);
            ui.label(format!("容量: {}", format_size(child.size)));
            if let Some(ref app) = child.app_type {
                ui.colored_label(
                    egui::Color32::from_rgb(100, 210, 255),
                    format!("識別アプリ: {}", app),
                );
            }
            if child.is_dir {
                ui.small("クリックしてこのフォルダを開く");
            }
        });

        if child.is_dir && item_resp.clicked() {
            clicked_idx = Some(idx);
        }
    }

    clicked_idx
}

/// 再帰的にディレクトリを走査してTreeNodeと拡張子統計を構築
fn build_tree(
    current_path: &Path,
    rel_dir: &Path,
    ext_stats: &mut HashMap<String, ExtStat>,
) -> TreeNode {
    let name = current_path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| current_path.to_string_lossy().to_string());

    let mut total_size: u64 = 0;
    let mut children: Vec<TreeNode> = Vec::new();
    let mut top_level_markers = HashSet::new();

    if let Ok(rd) = fs::read_dir(current_path) {
        for entry in rd.flatten() {
            let child_path = entry.path();
            let child_name = entry.file_name().to_string_lossy().to_string();
            top_level_markers.insert(child_name.clone());

            let Ok(file_type) = entry.file_type() else {
                continue;
            };

            if file_type.is_dir() {
                let next_rel = rel_dir.join(&child_name);
                let child_node = build_tree(&child_path, &next_rel, ext_stats);
                total_size += child_node.size;
                children.push(child_node);
            } else if file_type.is_file() {
                if let Ok(meta) = entry.metadata() {
                    let f_size = meta.len();
                    total_size += f_size;
                    record_extension(&child_path, rel_dir, f_size, ext_stats);
                    children.push(TreeNode {
                        name: child_name,
                        is_dir: false,
                        size: f_size,
                        app_type: None,
                        children: Vec::new(),
                    });
                }
            }
        }
    }

    children.sort_by(|a, b| b.size.cmp(&a.size));
    let app_type = detect_application(current_path, &top_level_markers);

    TreeNode {
        name,
        is_dir: true,
        size: total_size,
        app_type,
        children,
    }
}

fn record_extension(
    file_path: &Path,
    rel_dir: &Path,
    size: u64,
    ext_stats: &mut HashMap<String, ExtStat>,
) {
    let ext = file_path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| format!(".{}", s.to_lowercase()))
        .unwrap_or_else(|| "(拡張子なし)".to_string());

    let folder_label = if rel_dir.as_os_str().is_empty() {
        "(ルート直下)".to_string()
    } else {
        format!("{}/", rel_dir.to_string_lossy().replace('\\', "/"))
    };

    let stat = ext_stats.entry(ext).or_default();
    stat.total_size += size;
    *stat.by_folder.entry(folder_label).or_insert(0) += size;
}

fn detect_application(path: &Path, markers: &HashSet<String>) -> Option<String> {
    if let Some(ext) = path.extension().and_then(|s| s.to_str()) {
        if ext.eq_ignore_ascii_case("app") {
            return Some("macOS Application".to_string());
        }
    }
    if markers.contains("Cargo.toml") {
        return Some("Rust Project".to_string());
    }
    if markers.contains("package.json") {
        return Some("Node.js / Web App".to_string());
    }
    if markers.contains("Assets") && markers.contains("ProjectSettings") {
        return Some("Unity Project".to_string());
    }
    if markers.iter().any(|m| m.ends_with(".uproject")) {
        return Some("Unreal Engine".to_string());
    }
    if markers.contains("pyproject.toml") || markers.contains("requirements.txt") {
        return Some("Python Project".to_string());
    }
    if markers.contains("pom.xml")
        || markers.contains("build.gradle")
        || markers.contains("build.gradle.kts")
    {
        return Some("Java / Kotlin App".to_string());
    }
    if markers.contains("docker-compose.yml") || markers.contains("Dockerfile") {
        return Some("Docker Project".to_string());
    }
    if markers.iter().any(|m| m.ends_with(".exe")) {
        return Some("Windows App".to_string());
    }
    if markers.contains(".git") {
        return Some("Git Repository".to_string());
    }
    None
}

fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut size = bytes as f64;
    let mut unit_idx = 0;

    while size >= 1024.0 && unit_idx < UNITS.len() - 1 {
        size /= 1024.0;
        unit_idx += 1;
    }

    if unit_idx == 0 {
        format!("{} B", bytes)
    } else {
        format!("{:.2} {}", size, UNITS[unit_idx])
    }
}
