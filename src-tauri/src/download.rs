//! Descarga paralela con verificación SHA-1 y reutilización de archivos ya
//! válidos (clave del arranque rápido: en lanzamientos siguientes apenas
//! hay red ni disco innecesario).

use anyhow::{Context, Result};
use sha1::{Digest, Sha1};
use std::path::{Path, PathBuf};
use tokio::io::AsyncReadExt;

pub fn http_client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent(concat!("KuraiLauncher/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(30))
        .build()?)
}

async fn sha1_of_file(path: &Path) -> Result<String> {
    let mut file = tokio::fs::File::open(path).await?;
    let mut hasher = Sha1::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// ¿El archivo ya existe y es válido?
/// - Con SHA-1 esperado: se verifica el hash (librerías/cliente, pocos archivos).
/// - Solo tamaño: se compara la longitud (miles de assets).
async fn is_valid(path: &Path, sha1: &str, size: u64, verify_sha: bool) -> bool {
    let Ok(meta) = tokio::fs::metadata(path).await else {
        return false;
    };
    if meta.len() == 0 {
        return false;
    }
    if verify_sha && !sha1.is_empty() {
        if size > 0 && meta.len() != size {
            return false;
        }
        return match sha1_of_file(path).await {
            Ok(actual) => actual.eq_ignore_ascii_case(sha1),
            Err(_) => false,
        };
    }
    size == 0 || meta.len() == size
}

#[derive(Debug, Clone)]
pub struct DownloadTask {
    pub url: String,
    pub path: PathBuf,
    pub sha1: String,
    pub size: u64,
    pub verify_sha: bool,
}

/// Descarga un archivo a su ruta final pasando por un `.part` temporal
/// (rename atómico) y verificando SHA-1 cuando se pide.
pub async fn ensure_file(client: &reqwest::Client, task: &DownloadTask) -> Result<()> {
    if is_valid(&task.path, &task.sha1, task.size, task.verify_sha).await {
        return Ok(());
    }
    if let Some(parent) = task.path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let mut resp = client
        .get(&task.url)
        .send()
        .await
        .with_context(|| format!("descargando {}", task.url))?
        .error_for_status()
        .with_context(|| format!("HTTP descargando {}", task.url))?;

    let part_path = task.path.with_extension("part");
    let mut file = tokio::fs::File::create(&part_path).await?;
    let mut hasher = if task.verify_sha && !task.sha1.is_empty() {
        Some(Sha1::new())
    } else {
        None
    };
    use tokio::io::AsyncWriteExt;
    while let Some(chunk) = resp.chunk().await? {
        if let Some(h) = hasher.as_mut() {
            h.update(&chunk);
        }
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    drop(file);

    if let Some(h) = hasher {
        let actual = hex::encode(h.finalize());
        if !actual.eq_ignore_ascii_case(&task.sha1) {
            let _ = tokio::fs::remove_file(&part_path).await;
            anyhow::bail!(
                "SHA-1 no coincide para {} (esperado {}, obtenido {})",
                task.path.display(),
                task.sha1,
                actual
            );
        }
    }
    tokio::fs::rename(&part_path, &task.path).await?;
    Ok(())
}

/// Descarga `tasks` con concurrencia acotada. `on_progress(done, total)`
/// se invoca tras cada archivo completado (incluidos los ya válidos).
pub async fn download_all<F>(
    client: &reqwest::Client,
    tasks: Vec<DownloadTask>,
    concurrency: usize,
    mut on_progress: F,
) -> Result<()>
where
    F: FnMut(u64, u64),
{
    use futures_util::StreamExt;
    let total = tasks.len() as u64;
    if total == 0 {
        return Ok(());
    }
    // Validación rápida en paralelo de lo ya descargado: si todo está en
    // disco, esto es lo único que se ejecuta en lanzamientos siguientes.
    let mut done: u64 = 0;
    let mut stream = futures_util::stream::iter(tasks)
        .map(|task| {
            let client = client.clone();
            async move { ensure_file(&client, &task).await }
        })
        .buffer_unordered(concurrency.max(1));
    let mut first_err: Option<anyhow::Error> = None;
    while let Some(res) = stream.next().await {
        done += 1;
        if res.is_err() && first_err.is_none() {
            first_err = res.err();
        }
        on_progress(done, total);
    }
    match first_err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

pub async fn fetch_json<T: serde::de::DeserializeOwned>(
    client: &reqwest::Client,
    url: &str,
) -> Result<T> {
    let resp = client.get(url).send().await?.error_for_status()?;
    Ok(resp.json().await?)
}
