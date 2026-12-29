use std::path::Path;

/// Đọc GOOGLE_CLIENT_ID / GOOGLE_CLIENT_SECRET từ file `.env` ở gốc dự án
/// và nhúng vào binary (đọc lại qua `option_env!` trong auth.rs).
/// Biến môi trường lúc build được ưu tiên hơn file `.env`.
fn main() {
    const KEYS: [&str; 2] = ["GOOGLE_CLIENT_ID", "GOOGLE_CLIENT_SECRET"];
    let env_file = Path::new("../.env");
    println!("cargo:rerun-if-changed=../.env");
    for key in KEYS {
        println!("cargo:rerun-if-env-changed={key}");
    }

    let from_file = std::fs::read_to_string(env_file).unwrap_or_default();
    for key in KEYS {
        let value = std::env::var(key).ok().map(|v| clean(&v)).filter(|v| !v.is_empty()).or_else(|| {
            from_file.lines().find_map(|line| {
                let line = line.trim().strip_prefix("export ").unwrap_or(line.trim());
                let (k, v) = line.split_once('=')?;
                (k.trim() == key).then(|| clean(v))
            })
        });
        if let Some(v) = value.filter(|v| !v.is_empty()) {
            println!("cargo:rustc-env={key}={v}");
        }
    }

    tauri_build::build()
}

/// Bỏ khoảng trắng, dấu nháy và ký tự xuống dòng lạ (U+2028) khi copy/paste
fn clean(v: &str) -> String {
    v.trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control() && *c != '\u{2028}' && *c != '\u{2029}')
        .collect()
}
