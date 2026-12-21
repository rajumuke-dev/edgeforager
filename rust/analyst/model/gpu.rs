//! Native llama.cpp onboarding. Never select a hosted model or pass arbitrary
//! server flags from user configuration.
use super::*;
use crate::analyst::resources;

pub(super) const ID: &str = "local-gguf";

pub(super) fn gguf_spec(path: &Path) -> V {
    json!({
        "id": ID, "role": "chat", "backend": "llama-server",
        "display_name": "Local GGUF", "alias": ID, "model_path": path,
        "context_window": 16384, "max_tokens": 2048, "reasoning": false,
        "extra_args": ["--jinja", "-ngl", "99", "--cache-ram", "0"]
    })
}

fn device(text: &str) -> Option<&str> {
    text.lines().map(str::trim).find(|line| {
        let Some((id, _)) = line.split_once(':') else {
            return false;
        };
        matches!(
            id.trim_end_matches(|c: char| c.is_ascii_digit()),
            "CUDA" | "ROCm" | "Vulkan" | "SYCL" | "HIP"
        )
    })
}

fn check_device() -> Result<()> {
    let server = llama_server()?;
    let info = clean("timeout")
        .arg("15")
        .arg(&server)
        .arg("--list-devices")
        .output()?;
    ensure!(
        info.status.success(),
        "Cannot run {} --list-devices. Set EDGEFORAGER_LLAMA_SERVER to a GPU-enabled llama-server binary.",
        server.display()
    );
    let output = format!(
        "{}\n{}",
        String::from_utf8_lossy(&info.stdout),
        String::from_utf8_lossy(&info.stderr)
    );
    let gpu = device(&output).context("llama-server reports no GPU. Check drivers and the llama.cpp GPU backend. See docs/linux-gpu.md.")?;
    eprintln!("GPU detected by llama-server · {gpu}");
    Ok(())
}

fn validate_gguf(path: &Path) -> Result<()> {
    ensure!(
        path.extension().is_some_and(|e| e == "gguf"),
        "Choose a .gguf file"
    );
    let name = path.file_name().unwrap().to_string_lossy();
    let shard = Regex::new(r"-(\d{5})-of-\d{5}\.gguf$")?;
    ensure!(
        !name.to_lowercase().starts_with("mmproj")
            && shard.captures(&name).is_none_or(|c| &c[1] == "00001"),
        "Choose the first text model shard, not a projector or later shard"
    );
    for part in parts(path)? {
        ensure!(part.is_file(), "Missing model file {}", part.display());
        let mut magic = [0; 4];
        fs::File::open(&part)?.read_exact(&mut magic)?;
        ensure!(
            &magic == b"GGUF",
            "Invalid GGUF header in {}",
            part.display()
        );
    }
    Ok(())
}

pub fn gpu_model(requested: Option<&str>, verify: bool) -> Result<String> {
    let models = catalog()?;
    let existing = home()
        .join("profile.json")
        .try_exists()?
        .then(crate::profile)
        .transpose()?;
    let active = existing
        .as_ref()
        .and_then(|p| p["active_chat_model"].as_str());
    let custom = requested
        .filter(|s| s.ends_with(".gguf"))
        .map(|s| {
            expand(s)
                .canonicalize()
                .context("Cannot locate the selected GGUF file")
        })
        .transpose()?;
    let spec = if let Some(path) = &custom {
        ensure!(
            models.get(ID).is_none() || models[ID]["resolved_path"] == json!(path),
            "A different local GGUF is configured. Use a separate EDGEFORAGER_HOME."
        );
        let mut model = gguf_spec(path);
        model["resolved_path"] = json!(path);
        model["installed"] = json!(true);
        model
    } else if let Some(id) = requested.or(active) {
        models[id].clone()
    } else if models[ID]["backend"] == "llama-server" {
        models[ID].clone()
    } else {
        let config = read_json(root().join("config/models.json"))?;
        let default = config["default_chat_model"].as_str().unwrap_or("");
        models.as_object().context("Expected a model catalog")?.values()
            .filter(|m| m["role"] == "chat" && m["backend"] == "llama-server" && m["installed"] == true)
            .min_by_key(|m| (m["id"] != default, model_reserve_bytes(m).unwrap_or(u64::MAX)))
            .cloned().context("No installed local chat model. Use ./install.sh --gpu=/path/to/chat.gguf or see docs/linux-gpu.md.")?
    };
    ensure!(
        spec["backend"] == "llama-server" && spec["role"] == "chat" && spec["installed"] == true,
        "GPU setup requires an installed local llama-server chat model. Existing profiles are preserved. Use a separate EDGEFORAGER_HOME for a new trial."
    );
    let id = spec["id"].as_str().context("Missing model ID")?.to_owned();
    ensure!(
        active.is_none_or(|a| a == id),
        "The existing profile uses another model. Use a separate EDGEFORAGER_HOME for a new trial."
    );
    validate_gguf(Path::new(
        spec["resolved_path"]
            .as_str()
            .context("Missing model path")?,
    ))?;
    check_device()?;
    let reserve = model_reserve_bytes(&spec)?;
    let sample = resources::resources()?;
    if let Some(reason) = resources::reason(&sample, reserve, true) {
        bail!("{reason}");
    }
    eprintln!(
        "Local model · {id} · {:.1} GiB estimated host memory including startup allowance",
        reserve as f64 / (1u64 << 30) as f64
    );
    if verify {
        ensure!(!crate::stopping(), "Inference cancelled");
        eprintln!("Checking a synthetic local tool call. Loading weights can take a minute…");
        let client = Model::launch(spec, false).context("Local model startup failed. Check GPU memory and llama-server compatibility. See docs/linux-gpu.md.")?;
        tool_probe(&client)
            .context("Local streaming tool check failed. Use a tool-capable chat model.")?;
        if let Some(path) = custom
            && models.get(ID).is_none()
        {
            crate::save_json(home().join("gpu-model.json"), &json!(path))?;
        }
        eprintln!("Verified a local streamed tool call.");
    }
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gpu_backend_required() {
        assert!(device("Available devices:\n CPU: test").is_none());
        assert!(device("CUDA initialization failed: driver missing").is_none());
        assert_eq!(
            device("Available devices:\n  CUDA0: NVIDIA GB10"),
            Some("CUDA0: NVIDIA GB10")
        );
        assert!(device("ROCm0: device").is_some());
    }
    #[test]
    fn all_shards_are_checked_without_modifying_weights() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let first = tmp.path().join("chat-00001-of-00002.gguf");
        let second = tmp.path().join("chat-00002-of-00002.gguf");
        fs::write(&first, b"GGUF")?;
        assert!(validate_gguf(&first).is_err());
        fs::write(&second, b"fake")?;
        assert!(validate_gguf(&first).is_err());
        fs::write(&second, b"GGUF")?;
        validate_gguf(&first)?;
        assert!(validate_gguf(&second).is_err());
        assert_eq!(fs::read(&first)?, b"GGUF");
        Ok(())
    }
}
