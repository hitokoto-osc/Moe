#![forbid(unsafe_code)]
use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use std::{
    env,
    error::Error,
    fs,
    path::{Path, PathBuf},
};

fn main() -> Result<(), Box<dyn Error>> {
    let root = Path::new("../../webui/dist/client");
    let shell = root.join("_shell.html");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut generated = String::from("static ASSETS: &[(&str,&str,&[u8])] = &[\n");
    let mut policy = String::from("default-src 'self'; script-src 'self'");
    if shell.is_file() {
        let html = fs::read_to_string(&shell)?;
        for segment in html.split("<script").skip(1) {
            if let Some((_, rest)) = segment.split_once('>')
                && let Some((script, _)) = rest.split_once("</script>")
                && !script.is_empty()
            {
                let hash = STANDARD.encode(Sha256::digest(script.replace("\r\n", "\n").as_bytes()));
                policy.push_str(&format!(" 'sha256-{hash}'"));
            }
        }
        generated.push_str(&format!(
            "(\"\",\"text/html; charset=utf-8\",include_bytes!({:?})),\n",
            shell.canonicalize()?
        ));
        let mut files = fs::read_dir(root.join("assets"))?.collect::<Result<Vec<_>, _>>()?;
        files.sort_by_key(|entry| entry.file_name());
        for entry in files {
            let file = entry.path();
            let mime = match file.extension().and_then(|s| s.to_str()) {
                Some("js") => "text/javascript; charset=utf-8",
                Some("css") => "text/css; charset=utf-8",
                Some("woff2") => "font/woff2",
                _ => continue,
            };
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| "invalid asset name")?;
            generated.push_str(&format!(
                "({name:?},{mime:?},include_bytes!({:?})),\n",
                file.canonicalize()?
            ));
        }
    }
    // Radix injects runtime styles for modal scroll locking. Scripts still require hashes.
    policy.push_str("; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; form-action 'self'");
    generated.push_str(&format!("];\npub(super) const CSP:&str={policy:?};"));
    fs::write(PathBuf::from(env::var("OUT_DIR")?).join("ui.rs"), generated)?;
    Ok(())
}
