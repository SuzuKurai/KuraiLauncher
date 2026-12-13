//! Detección de Java 21+ (misma búsqueda que la versión Electron, ampliada
//! con JAVA_HOME y escaneo de cualquier JDK >= 21 instalado).

use std::path::{Path, PathBuf};

fn javaw_name() -> &'static str {
    if cfg!(windows) {
        "javaw.exe"
    } else {
        "java"
    }
}

fn parse_major(name: &str) -> Option<i32> {
    let lower = name.to_lowercase();
    // 1) Número tras "jdk" (jdk-21, jdk-25.0.1, jdk21): la versión mayor real.
    let mut search_from = 0;
    while let Some(rel) = lower[search_from..].find("jdk") {
        let rest = &lower[search_from + rel + 3..];
        let rest = rest.trim_start_matches(['-', '_']);
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(n) = digits.parse::<i32>() {
            if (8..=40).contains(&n) {
                return Some(n);
            }
        }
        search_from += rel + 3;
        if search_from >= lower.len() {
            break;
        }
    }
    // 2) Token numérico inicial tipo "21.0.3" o "temurin-21" en nombres Java.
    if lower.contains("jdk")
        || lower.contains("java")
        || lower.contains("temurin")
        || lower.contains("corretto")
    {
        for token in lower.split(['-', '_', '/', ' ']) {
            let first = token.split('.').next().unwrap_or("");
            // Debe ser el primer número del token y con pinta de major (>= 2 dígitos o seguido de '.')
            let plausible = first.len() >= 2 || token.contains('.');
            if plausible {
                if let Ok(n) = first.parse::<i32>() {
                    if (8..=40).contains(&n) {
                        return Some(n);
                    }
                }
            }
        }
    }
    // 3) Fallback: "21" o "25" suelto en el nombre (comportamiento original)
    for cand in ["jdk-25", "jdk-21", "25.", "21."] {
        if lower.contains(cand) {
            return Some(if cand.contains("25") { 25 } else { 21 });
        }
    }
    None
}

fn candidate_in(dir: &Path) -> Option<(i32, PathBuf)> {
    let exe = dir.join("bin").join(javaw_name());
    if exe.exists() {
        let major = dir
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(parse_major)
            .unwrap_or(21);
        Some((major, exe))
    } else {
        None
    }
}

fn scan_base(base: &Path, out: &mut Vec<(i32, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(base) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if let Some(c) = candidate_in(&p) {
                out.push(c);
            }
            // Un nivel extra: p.ej. "Eclipse Adoptium/jdk-21/bin" ya está cubierto;
            // algunos instaladores anidan "jdk-21.0.3+9/bin".
        }
    }
}

/// Ruta del Java más reciente >= 21, o None si no hay ninguno.
pub fn find_java() -> Option<PathBuf> {
    let mut candidates: Vec<(i32, PathBuf)> = Vec::new();

    if let Ok(jh) = std::env::var("JAVA_HOME") {
        if !jh.trim().is_empty() {
            if let Some(c) = candidate_in(Path::new(jh.trim())) {
                candidates.push(c);
            }
        }
    }

    let home = dirs::home_dir()?;
    let mut bases: Vec<PathBuf> = vec![
        home.join("AppData")
            .join("Local")
            .join("Programs")
            .join("Eclipse Adoptium"),
        PathBuf::from(r"C:\Program Files\Eclipse Adoptium"),
        PathBuf::from(r"C:\Program Files\Eclipse Foundation"),
        PathBuf::from(r"C:\Program Files\Microsoft"),
        PathBuf::from(r"C:\Program Files\Amazon Corretto"),
        PathBuf::from(r"C:\Program Files\Java"),
        PathBuf::from(r"C:\Program Files (x86)\Java"),
        PathBuf::from(r"C:\Program Files (x86)\Eclipse Adoptium"),
    ];
    if !cfg!(windows) {
        bases.push(PathBuf::from("/usr/lib/jvm"));
        bases.push(PathBuf::from("/opt/java"));
        bases.push(home.join(".sdkman").join("candidates").join("java"));
    }
    for base in &bases {
        scan_base(base, &mut candidates);
    }

    candidates.retain(|(major, _)| *major >= 21);
    candidates.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    candidates.into_iter().next().map(|(_, p)| p)
}

pub fn has_java() -> bool {
    find_java().is_some()
}

/// Ejecutable a usar al lanzar: el detectado o el fallback del PATH.
pub fn java_executable() -> PathBuf {
    find_java().unwrap_or_else(|| PathBuf::from(javaw_name()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_jdk_folder_names() {
        assert_eq!(parse_major("jdk-21.0.3_9"), Some(21));
        assert_eq!(parse_major("jdk-25.0.1"), Some(25));
        assert_eq!(parse_major("21."), Some(21));
        assert_eq!(parse_major("temurin-21"), Some(21));
    }
}
