use clap::Parser;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[derive(Parser, Debug)]
#[command(
    author,
    version,
    about = "フォルダ使用容量・拡張子割合・アプリ識別ツール"
)]
struct Args {
    /// 解析対象のディレクトリパス（省略時はカレントディレクトリ）
    #[arg(default_value = ".")]
    path: PathBuf,

    /// 表示する拡張子の最大件数
    #[arg(short, long, default_value_t = 10)]
    top_ext: usize,

    /// 各拡張子について表示する上位フォルダの件数
    #[arg(short = 'f', long, default_value_t = 2)]
    top_folders: usize,
}

struct EntryInfo {
    name: String,
    is_dir: bool,
    size: u64,
    app_type: Option<String>,
}

/// 拡張子ごとの合計サイズと、直下エントリ（フォルダ/ファイル）別の内訳
#[derive(Default)]
struct ExtStat {
    total_size: u64,
    by_root_entry: HashMap<String, u64>,
}

fn main() {
    let args = Args::parse();
    let target_path = &args.path;

    if !target_path.exists() || !target_path.is_dir() {
        eprintln!(
            "エラー: 有効なディレクトリを指定してください: {:?}",
            target_path
        );
        std::process::exit(1);
    }

    println!(
        "解析中: {:?} ...\n",
        fs::canonicalize(target_path).unwrap_or(target_path.clone())
    );

    let mut entries: Vec<EntryInfo> = Vec::new();
    let mut ext_stats: HashMap<String, ExtStat> = HashMap::new();
    let mut total_size: u64 = 0;

    let read_dir = match fs::read_dir(target_path) {
        Ok(rd) => rd,
        Err(e) => {
            eprintln!("ディレクトリの読み込みに失敗しました: {}", e);
            std::process::exit(1);
        }
    };

    for entry in read_dir.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let is_dir = path.is_dir();

        if is_dir {
            let root_label = format!("{}/", name);
            let (dir_size, app_type) = analyze_directory(&path, &root_label, &mut ext_stats);
            total_size += dir_size;
            entries.push(EntryInfo {
                name,
                is_dir: true,
                size: dir_size,
                app_type,
            });
        } else if let Ok(metadata) = entry.metadata() {
            let file_size = metadata.len();
            total_size += file_size;
            // 直下ファイルの場合は "." (ルート直下) として記録
            record_extension(&path, "(直下ファイル)", file_size, &mut ext_stats);
            entries.push(EntryInfo {
                name,
                is_dir: false,
                size: file_size,
                app_type: None,
            });
        }
    }

    // 容量の大きい順にソート
    entries.sort_by(|a, b| b.size.cmp(&a.size));

    // 1. フォルダ・ファイル一覧の出力
    println!(
        "=== フォルダ・ファイル使用容量一覧 (合計: {}) ===",
        format_size(total_size)
    );
    println!("{:<12} | {:<22} | {}", "容量", "識別アプリ/種別", "名前");
    println!("{}", "-".repeat(75));

    for item in &entries {
        let type_label = if let Some(ref app) = item.app_type {
            app.as_str()
        } else if item.is_dir {
            "[Folder]"
        } else {
            "[File]"
        };

        let display_name = if item.is_dir {
            format!("{}/", item.name)
        } else {
            item.name.clone()
        };

        println!(
            "{:<12} | {:<22} | {}",
            format_size(item.size),
            type_label,
            display_name
        );
    }

    // 2. 拡張子ごとの割合と含有フォルダの出力
    println!(
        "\n=== 拡張子別 容量割合 と 主な含有フォルダ (上位 {} 件) ===",
        args.top_ext
    );
    let mut ext_vec: Vec<(&String, &ExtStat)> = ext_stats.iter().collect();
    ext_vec.sort_by(|a, b| b.1.total_size.cmp(&a.1.total_size));

    println!(
        "{:<15} | {:<11} | {:<7} | {:<12} | {}",
        "拡張子", "容量", "割合", "グラフ", "多く含まれるフォルダ (上位)"
    );
    println!("{}", "-".repeat(95));

    for (ext, stat) in ext_vec.iter().take(args.top_ext) {
        let ratio = if total_size > 0 {
            (stat.total_size as f64 / total_size as f64) * 100.0
        } else {
            0.0
        };
        let bar_len = (ratio / 10.0).round() as usize; // 最大10文字のバー
        let bar = "█".repeat(bar_len);

        // この拡張子を多く含むフォルダをソートして上位を取得
        let mut folders: Vec<(&String, &u64)> = stat.by_root_entry.iter().collect();
        folders.sort_by(|a, b| b.1.cmp(a.1));

        let top_folders_str: Vec<String> = folders
            .iter()
            .take(args.top_folders)
            .map(|(folder_name, &f_size)| {
                let f_ratio = if stat.total_size > 0 {
                    (f_size as f64 / stat.total_size as f64) * 100.0
                } else {
                    0.0
                };
                format!("{} ({}, {:.0}%)", folder_name, format_size(f_size), f_ratio)
            })
            .collect();

        println!(
            "{:<15} | {:<11} | {:>6.2}% | {:<12} | {}",
            ext,
            format_size(stat.total_size),
            ratio,
            bar,
            top_folders_str.join(", ")
        );
    }
}

/// サブディレクトリを再帰的に走査し、合計サイズとアプリケーション種別を返す
fn analyze_directory(
    dir_path: &Path,
    root_label: &str,
    ext_stats: &mut HashMap<String, ExtStat>,
) -> (u64, Option<String>) {
    let mut size = 0;
    let mut top_level_markers = HashSet::new();

    if let Ok(rd) = fs::read_dir(dir_path) {
        for entry in rd.flatten() {
            top_level_markers.insert(entry.file_name().to_string_lossy().to_string());
        }
    }

    for entry in WalkDir::new(dir_path).into_iter().filter_map(|e| e.ok()) {
        if entry.file_type().is_file() {
            if let Ok(meta) = entry.metadata() {
                let f_size = meta.len();
                size += f_size;
                record_extension(entry.path(), root_label, f_size, ext_stats);
            }
        }
    }

    let app_type = detect_application(dir_path, &top_level_markers);
    (size, app_type)
}

/// 拡張子ごとのサイズと、所属するルートフォルダ別サイズを記録
fn record_extension(
    path: &Path,
    root_label: &str,
    size: u64,
    ext_stats: &mut HashMap<String, ExtStat>,
) {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| format!(".{}", s.to_lowercase()))
        .unwrap_or_else(|| "(拡張子なし)".to_string());

    let stat = ext_stats.entry(ext).or_default();
    stat.total_size += size;
    *stat
        .by_root_entry
        .entry(root_label.to_string())
        .or_insert(0) += size;
}

/// フォルダ名や内部の特定ファイルからアプリケーション・プロジェクトを識別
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
        return Some("Windows App (Portable)".to_string());
    }
    if markers.contains(".git") {
        return Some("Git Repository".to_string());
    }

    None
}

/// バイト数を読みやすい単位 (KB, MB, GB...) に変換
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
