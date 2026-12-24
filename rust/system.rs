//! Cross-platform operating system and GPU hardware detection for onboarding.
//! Pure parsers are unit-tested on every target so Linux, macOS and Windows
//! guidance stays accurate without requiring physical GPUs in CI.
use std::process::Command;

/// Minimum dedicated GPU VRAM (GiB) to recommend a local model by default.
pub const MIN_DISCRETE_VRAM_GIB: f64 = 8.0;
/// Minimum unified memory (GiB) on Apple Silicon or unified-memory GPUs to recommend a local model.
pub const MIN_UNIFIED_MEMORY_GIB: f64 = 16.0;
/// Below this VRAM (GiB), a GPU is treated as integrated / display-only rather than local-LLM capable.
const MIN_REPORTABLE_VRAM_GIB: f64 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    MacOs,
    Linux,
    Windows,
}

impl Os {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Linux
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::MacOs => "macOS",
            Self::Linux => "Linux",
            Self::Windows => "Windows",
        }
    }

    pub fn arch() -> &'static str {
        match std::env::consts::ARCH {
            "x86_64" => "x64",
            "aarch64" => "arm64",
            other => other,
        }
    }

    pub fn cli_command(self) -> &'static str {
        match self {
            Self::Windows => r#"& "$env:LOCALAPPDATA\Programs\EdgeForager\edgeforager.exe""#,
            Self::MacOs | Self::Linux => "~/.local/share/edgeforager-live/edgeforager",
        }
    }

    pub fn setup_command(self) -> &'static str {
        match self {
            Self::Windows => r#"& "$env:LOCALAPPDATA\Programs\EdgeForager\edgeforager.exe" setup"#,
            Self::MacOs => "~/.local/share/edgeforager-live/edgeforager setup",
            Self::Linux => "~/.local/share/edgeforager-live/edgeforager live --setup",
        }
    }

    pub fn openclaw_install_hint(self) -> &'static str {
        match self {
            Self::MacOs => {
                "Install OpenClaw (e.g. curl -fsSL https://openclaw.ai/install.sh | bash or see https://docs.openclaw.ai/install), reopen your terminal and run setup again."
            }
            Self::Linux => {
                "Install OpenClaw (e.g. curl -fsSL https://openclaw.ai/install.sh | bash or see https://docs.openclaw.ai/install), reopen your terminal and run setup again."
            }
            Self::Windows => {
                "Install OpenClaw from https://docs.openclaw.ai/install (PowerShell), reopen your terminal and run Setup again."
            }
        }
    }

    pub fn local_model_hint(self) -> &'static str {
        match self {
            Self::MacOs => {
                "Tip: Ollama (brew install ollama) or llama.cpp (brew install llama.cpp) works well with Apple Silicon Metal acceleration."
            }
            Self::Linux => {
                "Tip: Start a local server such as Ollama (https://ollama.com) or llama-server (llama.cpp with CUDA/ROCm) before selecting it in OpenClaw."
            }
            Self::Windows => {
                "Tip: Start a local server such as Ollama for Windows (https://ollama.com) or llama-server (llama.cpp) before selecting it in OpenClaw."
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum GpuStatus {
    /// Capable GPU or unified-memory silicon suitable for running a local model smoothly.
    Capable {
        name: String,
        memory_gib: f64,
        unified: bool,
    },
    /// GPU detected, but memory is below the recommended threshold for smooth local inference.
    Limited {
        name: String,
        memory_gib: f64,
        unified: bool,
    },
    /// No capable discrete GPU detected (standard CPU machine or basic integrated graphics).
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recommendation {
    Local,
    Hosted,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HardwareProfile {
    pub os: Os,
    pub arch: &'static str,
    pub gpu: GpuStatus,
}

impl HardwareProfile {
    pub fn recommends_local(&self) -> bool {
        self.recommendation() == Recommendation::Local
    }

    pub fn recommendation(&self) -> Recommendation {
        match self.gpu {
            GpuStatus::Capable { .. } => Recommendation::Local,
            GpuStatus::Limited { .. } | GpuStatus::None => Recommendation::Hosted,
        }
    }

    pub fn platform_label(&self) -> String {
        format!("{} ({})", self.os.name(), self.arch)
    }

    pub fn hardware_summary(&self) -> String {
        match &self.gpu {
            GpuStatus::Capable {
                name,
                memory_gib,
                unified: true,
            } => format!("{name} ({memory_gib:.0} GiB unified memory)"),
            GpuStatus::Capable {
                name,
                memory_gib,
                unified: false,
            } => format!("{name} ({memory_gib:.1} GiB VRAM)"),
            GpuStatus::Limited {
                name,
                memory_gib,
                unified: true,
            } => format!(
                "{name} ({memory_gib:.0} GiB unified memory — tight for larger local models)"
            ),
            GpuStatus::Limited {
                name,
                memory_gib,
                unified: false,
            } => format!("{name} ({memory_gib:.1} GiB VRAM — limited for local models)"),
            GpuStatus::None => "No dedicated GPU detected (standard machine)".into(),
        }
    }

    pub fn recommendation_summary(&self) -> &'static str {
        match &self.gpu {
            GpuStatus::Capable { .. } => {
                "Local model — full control and privacy on your machine, no API fees"
            }
            GpuStatus::Limited { .. } => {
                "Hosted model provider (or a small 3B–4B local model if you prefer local control)"
            }
            GpuStatus::None => {
                "Hosted model provider (e.g. Anthropic, OpenAI, Google Gemini, Amazon Bedrock)"
            }
        }
    }
}

/// Detect the current operating system, architecture and GPU capability.
pub fn detect() -> HardwareProfile {
    let os = Os::current();
    let arch = Os::arch();
    let gpu = detect_gpu(os);
    HardwareProfile { os, arch, gpu }
}

fn detect_gpu(os: Os) -> GpuStatus {
    match os {
        Os::MacOs => detect_macos_gpu(),
        Os::Linux => detect_linux_gpu(),
        Os::Windows => detect_windows_gpu(),
    }
}

#[cfg(target_os = "macos")]
fn detect_macos_gpu() -> GpuStatus {
    if !cfg!(target_arch = "aarch64") {
        return GpuStatus::None;
    }
    let brand = Command::new("sysctl")
        .args(["-n", "machdep.cpu.brand_string"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Apple Silicon".into());
    let mem_bytes = Command::new("sysctl")
        .args(["-n", "hw.memsize"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .parse::<u64>()
                .ok()
        });
    match mem_bytes {
        Some(bytes) if bytes > 0 => parse_macos_apple_silicon(&brand, bytes),
        _ => GpuStatus::Capable {
            name: brand,
            memory_gib: MIN_UNIFIED_MEMORY_GIB,
            unified: true,
        },
    }
}

#[cfg(not(target_os = "macos"))]
fn detect_macos_gpu() -> GpuStatus {
    GpuStatus::None
}

#[cfg(target_os = "linux")]
fn detect_linux_gpu() -> GpuStatus {
    let sys_mem = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|text| parse_linux_meminfo(&text));
    if let Ok(out) = Command::new("nvidia-smi")
        .args([
            "--query-gpu=name,memory.total",
            "--format=csv,noheader,nounits",
        ])
        .output()
        && out.status.success()
        && let Some(status) = parse_nvidia_smi(&String::from_utf8_lossy(&out.stdout), sys_mem)
    {
        return status;
    }
    if let Some(status) = detect_linux_amd_gpu() {
        return status;
    }
    GpuStatus::None
}

#[cfg(target_os = "linux")]
fn detect_linux_amd_gpu() -> Option<GpuStatus> {
    let mut entries = Vec::new();
    if let Ok(cards) = std::fs::read_dir("/sys/class/drm") {
        for entry in cards.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if !name.starts_with("card") || name.contains('-') {
                continue;
            }
            let device = entry.path().join("device");
            let Ok(vram_text) = std::fs::read_to_string(device.join("mem_info_vram_total")) else {
                continue;
            };
            let Ok(vram_bytes) = vram_text.trim().parse::<u64>() else {
                continue;
            };
            let product = std::fs::read_to_string(device.join("product_name"))
                .ok()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "AMD Radeon GPU".into());
            entries.push((product, vram_bytes));
        }
    }
    let refs: Vec<(&str, u64)> = entries.iter().map(|(n, b)| (n.as_str(), *b)).collect();
    if let Some(status) = parse_amd_vram(&refs) {
        return Some(status);
    }
    // Fallback for ROCm hosts where /dev/kfd is present without sysfs VRAM reporting.
    if std::path::Path::new("/dev/kfd").exists() && entries.is_empty() {
        return Some(GpuStatus::Capable {
            name: "AMD ROCm GPU".into(),
            memory_gib: MIN_DISCRETE_VRAM_GIB,
            unified: false,
        });
    }
    None
}

#[cfg(not(target_os = "linux"))]
fn detect_linux_gpu() -> GpuStatus {
    GpuStatus::None
}

#[cfg(windows)]
pub fn powershell() -> anyhow::Result<Command> {
    use anyhow::Context;
    let windows = std::env::var_os("SystemRoot").context("Cannot find Windows")?;
    let mut command = Command::new(
        std::path::PathBuf::from(windows).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
    );
    command.args(["-NoProfile", "-NonInteractive", "-Command"]);
    Ok(command)
}

#[cfg(windows)]
const WINDOWS_GPU_QUERY: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
$rows = @()
Get-ItemProperty 'HKLM:\SYSTEM\ControlSet001\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\0*' | ForEach-Object {
    if ($_.DriverDesc -and $_.DriverDesc -match 'NVIDIA|Radeon|Intel.*Arc') {
        $mem = 0
        if ($_.'HardwareInformation.qwMemorySize' -is [int64] -or $_.'HardwareInformation.qwMemorySize' -is [uint64] -or $_.'HardwareInformation.qwMemorySize' -is [int]) {
            $mem = [uint64]$_.'HardwareInformation.qwMemorySize'
        } elseif ($_.'HardwareInformation.MemorySize' -is [byte[]] -and $_.'HardwareInformation.MemorySize'.Length -ge 4) {
            $mem = [uint64][BitConverter]::ToUInt32($_.'HardwareInformation.MemorySize', 0)
        }
        $rows += "$($_.DriverDesc)|$mem"
    }
}
if ($rows.Count -eq 0) {
    Get-CimInstance Win32_VideoController | ForEach-Object {
        if ($_.Name -and $_.Name -match 'NVIDIA|Radeon|Intel.*Arc') {
            $mem = if ($_.AdapterRAM) { [uint64]$_.AdapterRAM } else { 0 }
            $rows += "$($_.Name)|$mem"
        }
    }
}
$rows
"#;

#[cfg(windows)]
fn detect_windows_gpu() -> GpuStatus {
    if let Ok(out) = Command::new("nvidia-smi")
        .args([
            "--query-gpu=name,memory.total",
            "--format=csv,noheader,nounits",
        ])
        .output()
        && out.status.success()
        && let Some(status) = parse_nvidia_smi(&String::from_utf8_lossy(&out.stdout), None)
    {
        return status;
    }
    if let Ok(mut cmd) = powershell()
        && let Ok(out) = cmd.arg(WINDOWS_GPU_QUERY).output()
        && out.status.success()
    {
        return parse_windows_adapters(&String::from_utf8_lossy(&out.stdout));
    }
    GpuStatus::None
}

#[cfg(not(windows))]
fn detect_windows_gpu() -> GpuStatus {
    GpuStatus::None
}

/// Parse `nvidia-smi --query-gpu=name,memory.total --format=csv,noheader,nounits`.
#[allow(dead_code)]
pub fn parse_nvidia_smi(output: &str, system_mem_gib: Option<f64>) -> Option<GpuStatus> {
    let mut best: Option<(String, f64, bool)> = None;
    for line in output.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((name, mem_raw)) = line.rsplit_once(',') else {
            continue;
        };
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        let mem_raw = mem_raw.trim();
        let (gib, unified) = if let Ok(mib) = mem_raw.parse::<f64>() {
            if !mib.is_finite() || mib <= 0.0 {
                continue;
            }
            (mib / 1024.0, false)
        } else if mem_raw.starts_with('[') {
            // Unified-memory NVIDIA GPUs (e.g. DGX Spark GB10, Jetson) report `[N/A]`.
            let Some(mem) = system_mem_gib.filter(|m| m.is_finite() && *m > 0.0) else {
                continue;
            };
            (mem, true)
        } else {
            continue;
        };
        if best.as_ref().is_none_or(|(_, cur, _)| gib > *cur) {
            best = Some((name.to_owned(), gib, unified));
        }
    }
    let (name, memory_gib, unified) = best?;
    let threshold = if unified {
        MIN_UNIFIED_MEMORY_GIB
    } else {
        MIN_DISCRETE_VRAM_GIB
    };
    if memory_gib >= threshold {
        Some(GpuStatus::Capable {
            name,
            memory_gib,
            unified,
        })
    } else if memory_gib >= MIN_REPORTABLE_VRAM_GIB {
        Some(GpuStatus::Limited {
            name,
            memory_gib,
            unified,
        })
    } else {
        Some(GpuStatus::None)
    }
}

/// Parse `MemTotal:` from Linux `/proc/meminfo` into GiB.
#[allow(dead_code)]
pub fn parse_linux_meminfo(meminfo: &str) -> Option<f64> {
    for line in meminfo.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            let kb: f64 = rest.split_whitespace().next()?.parse().ok()?;
            if kb.is_finite() && kb > 0.0 {
                return Some(kb / (1024.0 * 1024.0));
            }
        }
    }
    None
}

/// Parse AMD sysfs `(product_name, vram_bytes)` pairs into a `GpuStatus`.
#[allow(dead_code)]
pub fn parse_amd_vram(entries: &[(&str, u64)]) -> Option<GpuStatus> {
    let &(name, bytes) = entries.iter().max_by_key(|(_, b)| *b)?;
    let gib = bytes as f64 / (1u64 << 30) as f64;
    if gib >= MIN_DISCRETE_VRAM_GIB {
        Some(GpuStatus::Capable {
            name: name.to_owned(),
            memory_gib: gib,
            unified: false,
        })
    } else if gib >= MIN_REPORTABLE_VRAM_GIB {
        Some(GpuStatus::Limited {
            name: name.to_owned(),
            memory_gib: gib,
            unified: false,
        })
    } else {
        Some(GpuStatus::None)
    }
}

/// Classify Apple Silicon unified memory.
#[allow(dead_code)]
pub fn parse_macos_apple_silicon(brand: &str, memsize_bytes: u64) -> GpuStatus {
    let name = if brand.trim().is_empty() {
        "Apple Silicon".to_owned()
    } else {
        brand.trim().to_owned()
    };
    let gib = memsize_bytes as f64 / (1u64 << 30) as f64;
    if gib >= MIN_UNIFIED_MEMORY_GIB {
        GpuStatus::Capable {
            name,
            memory_gib: gib,
            unified: true,
        }
    } else {
        GpuStatus::Limited {
            name,
            memory_gib: gib,
            unified: true,
        }
    }
}

/// Parse `Name|Bytes` lines produced by the Windows GPU PowerShell probe.
#[allow(dead_code)]
pub fn parse_windows_adapters(output: &str) -> GpuStatus {
    let mut best: Option<(String, f64)> = None;
    for line in output.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((name, bytes_raw)) = line.rsplit_once('|') else {
            continue;
        };
        let name = name.trim();
        let Ok(bytes) = bytes_raw.trim().parse::<u64>() else {
            continue;
        };
        let gib = bytes as f64 / (1u64 << 30) as f64;
        if best.as_ref().is_none_or(|(_, cur)| gib > *cur) {
            best = Some((name.to_owned(), gib));
        }
    }
    let Some((name, memory_gib)) = best else {
        return GpuStatus::None;
    };
    if memory_gib >= MIN_DISCRETE_VRAM_GIB {
        GpuStatus::Capable {
            name,
            memory_gib,
            unified: false,
        }
    } else if memory_gib >= MIN_REPORTABLE_VRAM_GIB {
        GpuStatus::Limited {
            name,
            memory_gib,
            unified: false,
        }
    } else {
        GpuStatus::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nvidia_smi_distinguishes_capable_limited_and_unified_gpus() {
        let rtx = parse_nvidia_smi("NVIDIA GeForce RTX 4090, 24564\n", None).unwrap();
        assert!(matches!(rtx, GpuStatus::Capable { unified: false, .. }));

        let small = parse_nvidia_smi("NVIDIA GeForce GTX 1650, 4096\n", None).unwrap();
        assert!(matches!(small, GpuStatus::Limited { unified: false, .. }));

        let tiny = parse_nvidia_smi("NVIDIA GeForce GT 710, 1024\n", None).unwrap();
        assert_eq!(tiny, GpuStatus::None);

        // Multi-GPU picks the largest VRAM card
        let multi = parse_nvidia_smi(
            "NVIDIA GeForce GTX 1050, 2048\nNVIDIA RTX A4000, 16384\n",
            None,
        )
        .unwrap();
        match multi {
            GpuStatus::Capable {
                name, memory_gib, ..
            } => {
                assert_eq!(name, "NVIDIA RTX A4000");
                assert!((memory_gib - 16.0).abs() < 0.1);
            }
            other => panic!("expected capable GPU, got {other:?}"),
        }

        // Unified memory (e.g. DGX Spark GB10) reports [N/A]
        let spark = parse_nvidia_smi("NVIDIA GB10, [N/A]\n", Some(128.0)).unwrap();
        assert!(matches!(spark, GpuStatus::Capable { unified: true, .. }));
    }

    #[test]
    fn linux_meminfo_and_amd_vram_parse_accurately() {
        let mem = parse_linux_meminfo("MemTotal:       134217728 kB\nMemFree: 1000 kB\n").unwrap();
        assert!((mem - 128.0).abs() < 0.1);

        // Integrated 512 MiB Radeon APU is treated as normal machine (None)
        let igpu = parse_amd_vram(&[("AMD Radeon Graphics", 512 * 1024 * 1024)]).unwrap();
        assert_eq!(igpu, GpuStatus::None);

        // Discrete 16 GiB Radeon is Capable
        let dgpu = parse_amd_vram(&[("AMD Radeon RX 7800 XT", 16 * (1u64 << 30))]).unwrap();
        assert!(matches!(dgpu, GpuStatus::Capable { unified: false, .. }));
    }

    #[test]
    fn apple_silicon_checks_unified_memory_threshold() {
        let air_8 = parse_macos_apple_silicon("Apple M2", 8 * (1u64 << 30));
        assert!(matches!(air_8, GpuStatus::Limited { unified: true, .. }));

        let pro_18 = parse_macos_apple_silicon("Apple M3 Pro", 18 * (1u64 << 30));
        assert!(matches!(pro_18, GpuStatus::Capable { unified: true, .. }));
    }

    #[test]
    fn windows_adapters_ignore_integrated_and_detect_discrete_vram() {
        // Integrated Radeon with 512 MiB VRAM -> None (recommend hosted provider)
        let igpu = parse_windows_adapters("AMD Radeon(TM) Graphics|536870912\n");
        assert_eq!(igpu, GpuStatus::None);

        // RTX 4070 with 12 GiB VRAM -> Capable (recommend local model)
        let rtx = parse_windows_adapters(
            "AMD Radeon(TM) Graphics|536870912\nNVIDIA GeForce RTX 4070|12884901888\n",
        );
        match rtx {
            GpuStatus::Capable {
                name, memory_gib, ..
            } => {
                assert_eq!(name, "NVIDIA GeForce RTX 4070");
                assert!((memory_gib - 12.0).abs() < 0.1);
            }
            other => panic!("expected capable GPU, got {other:?}"),
        }

        // Empty output -> None
        assert_eq!(parse_windows_adapters(""), GpuStatus::None);
    }

    #[cfg(windows)]
    #[test]
    fn windows_powershell_query_handles_single_and_multiple_adapters() -> anyhow::Result<()> {
        for (adapters, expected_capable) in [
            (
                "@([pscustomobject]@{Name='Intel UHD Graphics';AdapterRAM=[uint64]1073741824})",
                false,
            ),
            (
                "@([pscustomobject]@{Name='AMD Radeon(TM) Graphics';AdapterRAM=[uint64]536870912})",
                false,
            ),
            (
                "@([pscustomobject]@{Name='Intel UHD Graphics';AdapterRAM=[uint64]1073741824},[pscustomobject]@{Name='NVIDIA GeForce RTX 4080';AdapterRAM=[uint64]17179869184})",
                true,
            ),
        ] {
            let script = format!(
                "function Get-ItemProperty {{ @() }}; function Get-CimInstance {{ {adapters} }}; {WINDOWS_GPU_QUERY}"
            );
            let out = powershell()?.arg(script).output()?;
            assert!(out.status.success(), "{out:?}");
            let status = parse_windows_adapters(&String::from_utf8_lossy(&out.stdout));
            assert_eq!(
                matches!(status, GpuStatus::Capable { .. }),
                expected_capable
            );
        }
        Ok(())
    }

    #[test]
    fn hardware_profile_recommendations_match_gpu_capability() {
        let capable = HardwareProfile {
            os: Os::MacOs,
            arch: "arm64",
            gpu: GpuStatus::Capable {
                name: "Apple M3 Max".into(),
                memory_gib: 36.0,
                unified: true,
            },
        };
        assert!(capable.recommends_local());
        assert_eq!(capable.recommendation(), Recommendation::Local);
        assert!(capable.recommendation_summary().contains("Local model"));

        let normal = HardwareProfile {
            os: Os::Windows,
            arch: "x64",
            gpu: GpuStatus::None,
        };
        assert!(!normal.recommends_local());
        assert_eq!(normal.recommendation(), Recommendation::Hosted);
        assert!(normal.recommendation_summary().contains("Hosted model"));
    }
}
