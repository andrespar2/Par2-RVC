// Herramienta de publicacion: sube un recurso grande a un GitHub Release con reqwest.
// Uso: upload_asset <owner> <repo> <release_id> <archivo> [content_type]
// Token: variable de entorno PAR2RVC_SYNC_TOKEN. Salida: JSON del recurso subido.
use std::path::Path;
use std::time::Instant;

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 5 {
        eprintln!("Uso: upload_asset <owner> <repo> <release_id> <archivo> [content_type]");
        std::process::exit(2);
    }
    let owner = &args[1];
    let repo = &args[2];
    let release_id = &args[3];
    let path = Path::new(&args[4]);
    let content_type = args
        .get(5)
        .cloned()
        .unwrap_or_else(|| "application/octet-stream".to_string());
    let token = match std::env::var("PAR2RVC_SYNC_TOKEN") {
        Ok(t) if !t.trim().is_empty() => t.trim().to_string(),
        _ => {
            eprintln!("Falta PAR2RVC_SYNC_TOKEN");
            std::process::exit(2);
        }
    };
    let file_name = match path.file_name() {
        Some(n) => n.to_string_lossy().to_string(),
        None => {
            eprintln!("Ruta de archivo invalida");
            std::process::exit(2);
        }
    };
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("No se pudo leer {}: {e}", path.display());
            std::process::exit(2);
        }
    };
    let size = bytes.len();
    let client = reqwest::Client::builder()
        .user_agent("Par2RVC-Release")
        .timeout(std::time::Duration::from_secs(7200))
        .build()
        .expect("cliente HTTP");
    let url = format!(
        "https://uploads.github.com/repos/{owner}/{repo}/releases/{release_id}/assets"
    );
    eprintln!("[upload] {file_name} ({:.1} MiB)...", size as f64 / 1_048_576.0);
    let started = Instant::now();
    let resp = client
        .post(&url)
        .query(&[("name", file_name.as_str())])
        .bearer_auth(&token)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .header("Content-Type", content_type)
        .body(bytes)
        .send()
        .await;
    let resp = match resp {
        Ok(r) => r,
        Err(e) => {
            eprintln!("Error de red subiendo {file_name}: {e}");
            std::process::exit(1);
        }
    };
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        eprintln!("GitHub respondio {status}: {}", &text[..text.len().min(500)]);
        std::process::exit(1);
    }
    let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    let uploaded_size = value.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
    if uploaded_size != size as u64 {
        eprintln!("Tamano inesperado tras subir: {uploaded_size} != {size}");
        std::process::exit(1);
    }
    eprintln!(
        "[upload] {} subido en {:.0}s ({:.2} MiB/s)",
        file_name,
        started.elapsed().as_secs_f64(),
        (size as f64 / 1_048_576.0) / started.elapsed().as_secs_f64().max(0.001)
    );
    println!(
        "{}",
        serde_json::json!({
            "name": value.get("name"),
            "size": uploaded_size,
            "id": value.get("id"),
            "browser_download_url": value.get("browser_download_url")
        })
    );
}
