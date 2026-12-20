use crate::protocol::SeedStopPolicy;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct DaemonConfig {
    pub state_dir: PathBuf,
    pub default_output_dir: PathBuf,
    pub download_limit_bps: Option<u64>,
    pub upload_limit_bps: Option<u64>,
    pub dht_enabled: bool,
    pub listen_port: u16,
    pub seed_stop_policy: SeedStopPolicy,
    pub seed_target_ratio: f64,
}

impl Default for DaemonConfig {
    fn default() -> Self {
        Self {
            state_dir: PathBuf::from("./torrent-state"),
            default_output_dir: PathBuf::from("./downloads"),
            download_limit_bps: None,
            upload_limit_bps: None,
            dht_enabled: true,
            listen_port: 0,
            seed_stop_policy: SeedStopPolicy::StopOnComplete,
            seed_target_ratio: 1.0,
        }
    }
}

impl DaemonConfig {
    /// Parses minimal CLI arguments passed by MacFetch / WinFetch:
    /// `--state-dir <path> [--output-dir <path>] [--listen-port <port>] [--no-dht]`
    pub fn from_args(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut cfg = Self::default();
        let mut iter = args.into_iter().skip(1);
        while let Some(arg) = iter.next() {
            match arg.as_str() {
                "--state-dir" => {
                    let val = iter
                        .next()
                        .ok_or_else(|| "--state-dir requires a path".to_string())?;
                    cfg.state_dir = PathBuf::from(val);
                }
                "--output-dir" => {
                    let val = iter
                        .next()
                        .ok_or_else(|| "--output-dir requires a path".to_string())?;
                    cfg.default_output_dir = PathBuf::from(val);
                }
                "--listen-port" => {
                    let val = iter
                        .next()
                        .ok_or_else(|| "--listen-port requires a number".to_string())?;
                    cfg.listen_port = val
                        .parse::<u16>()
                        .map_err(|_| format!("invalid --listen-port value: {val}"))?;
                }
                "--no-dht" => {
                    cfg.dht_enabled = false;
                }
                other => return Err(format!("unknown argument: {other}")),
            }
        }
        Ok(cfg)
    }

    pub fn should_stop_seeding(&self, finished: bool, total_bytes: u64, uploaded_bytes: u64) -> bool {
        if !finished {
            return false;
        }
        match self.seed_stop_policy {
            SeedStopPolicy::StopOnComplete => true,
            SeedStopPolicy::Ratio => {
                if total_bytes == 0 {
                    return true;
                }
                let ratio = uploaded_bytes as f64 / total_bytes as f64;
                ratio >= self.seed_target_ratio.max(0.0)
            }
            SeedStopPolicy::Manual => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cli_flags() {
        let args = vec![
            "fetch-torrentd".into(),
            "--state-dir".into(),
            "/tmp/state".into(),
            "--output-dir".into(),
            "/tmp/out".into(),
            "--listen-port".into(),
            "51413".into(),
            "--no-dht".into(),
        ];
        let cfg = DaemonConfig::from_args(args).unwrap();
        assert_eq!(cfg.state_dir, PathBuf::from("/tmp/state"));
        assert_eq!(cfg.default_output_dir, PathBuf::from("/tmp/out"));
        assert_eq!(cfg.listen_port, 51413);
        assert!(!cfg.dht_enabled);
    }

    #[test]
    fn seeding_policy_stops_correctly() {
        let mut cfg = DaemonConfig::default();
        assert!(cfg.should_stop_seeding(true, 1000, 0));
        assert!(!cfg.should_stop_seeding(false, 1000, 2000));

        cfg.seed_stop_policy = SeedStopPolicy::Ratio;
        cfg.seed_target_ratio = 1.5;
        assert!(!cfg.should_stop_seeding(true, 1000, 1000));
        assert!(cfg.should_stop_seeding(true, 1000, 1500));

        cfg.seed_stop_policy = SeedStopPolicy::Manual;
        assert!(!cfg.should_stop_seeding(true, 1000, 10_000));
    }
}
