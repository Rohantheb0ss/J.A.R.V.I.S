use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub provider: String,
    pub codex_path: Option<PathBuf>,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub chatgpt: ChatGptConfig,
    pub agent: AgentLimits,
    pub memory: MemoryConfig,
    pub automation: AutomationConfig,
    pub skills: SkillsConfig,
    pub web: WebConfig,
    pub google: GoogleConfig,
    pub notifications: NotificationConfig,
    pub request_timeout_secs: u64,
    pub turn_timeout_secs: u64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NotificationConfig {
    pub enabled: bool,
    pub approval: bool,
    pub attention: bool,
    pub failure: bool,
    pub completion: bool,
    pub completion_min_seconds: u64,
}

impl Default for NotificationConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            approval: true,
            attention: true,
            failure: true,
            completion: false,
            completion_min_seconds: 30,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GoogleConfig {
    pub time_zone: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WebConfig {
    pub search_provider: SearchProvider,
    pub exa_mode: ExaMode,
    pub max_results: usize,
}

impl WebConfig {
    pub const MAX_RESULTS: usize = 10;

    pub fn result_limit(self) -> usize {
        self.max_results.min(Self::MAX_RESULTS)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SearchProvider {
    #[default]
    Exa,
    Brave,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExaMode {
    #[default]
    Auto,
    Lite,
}

impl Default for WebConfig {
    fn default() -> Self {
        Self {
            search_provider: SearchProvider::Exa,
            exa_mode: ExaMode::Auto,
            max_results: 5,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AutomationConfig {
    pub directory: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SkillsConfig {
    pub enabled: bool,
    pub directory: Option<PathBuf>,
}

impl Default for SkillsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            directory: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MemoryConfig {
    pub enabled: bool,
    pub automatic: bool,
    pub task_experiences: bool,
    pub directory: Option<PathBuf>,
    pub context_bytes: usize,
    pub recall_limit: usize,
    pub record_bytes: usize,
    pub experience_days: u32,
}

impl Default for MemoryConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            automatic: false,
            task_experiences: false,
            directory: None,
            context_bytes: 1800,
            recall_limit: 4,
            record_bytes: 480,
            experience_days: 90,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AgentLimits {
    pub model_turns: usize,
    pub desktop_progress_turns: usize,
    pub tool_calls: usize,
    pub duration_secs: u64,
    pub tool_secs: u64,
    pub tool_output_bytes: usize,
    pub context_bytes: usize,
}

impl Default for AgentLimits {
    fn default() -> Self {
        Self {
            model_turns: 8,
            desktop_progress_turns: 3,
            tool_calls: 16,
            duration_secs: 180,
            tool_secs: 5,
            tool_output_bytes: 16_384,
            context_bytes: 262_144,
        }
    }
}

impl AgentLimits {
    fn valid(&self) -> bool {
        (1..=16).contains(&self.model_turns)
            && self.desktop_progress_turns <= 3
            && (1..=32).contains(&self.tool_calls)
            && (1..=900).contains(&self.duration_secs)
            && (1..=30).contains(&self.tool_secs)
            && (256..=65_536).contains(&self.tool_output_bytes)
            && (4096..=1_048_576).contains(&self.context_bytes)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ChatGptConfig {
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub history_turns: usize,
    pub sol_defaults_applied: bool,
}

pub const NATIVE_MODEL: &str = "gpt-6.2-sol";
pub const NATIVE_EFFORT: &str = "medium";

impl Default for ChatGptConfig {
    fn default() -> Self {
        Self {
            model: Some(NATIVE_MODEL.into()),
            reasoning_effort: Some(NATIVE_EFFORT.into()),
            history_turns: 12,
            sol_defaults_applied: false,
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            provider: "codex".into(),
            codex_path: None,
            model: None,
            reasoning_effort: None,
            chatgpt: ChatGptConfig::default(),
            agent: AgentLimits::default(),
            memory: MemoryConfig::default(),
            automation: AutomationConfig::default(),
            skills: SkillsConfig::default(),
            web: WebConfig::default(),
            google: GoogleConfig::default(),
            notifications: NotificationConfig::default(),
            request_timeout_secs: 30,
            turn_timeout_secs: 180,
        }
    }
}

impl Config {
    pub fn path() -> Result<PathBuf> {
        dirs::config_dir()
            .map(|p| p.join("Jarvis").join("config.toml"))
            .ok_or_else(|| {
                Error::Setup(
                    "Cannot locate your configuration directory. Use --config PATH.".into(),
                )
            })
    }

    pub fn load(path: &Path) -> Result<Self> {
        let raw = match fs::read_to_string(path) {
            Ok(raw) => raw,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e.into()),
        };
        let mut config: Self = toml::from_str(&raw).map_err(|_| {
            Error::Setup(
                "Invalid configuration. Check the field names and types in config.example.toml."
                    .into(),
            )
        })?;
        if config.provider != "codex" {
            return Err(Error::Setup("The legacy 'provider' preference must be 'codex'. Native ChatGPT uses the 'chatgpt' subcommand.".into()));
        }
        if config.chatgpt.history_turns > 64 {
            return Err(Error::Setup(
                "ChatGPT history_turns must be between 0 and 64.".into(),
            ));
        }
        if !config.agent.valid() {
            return Err(Error::Setup(
                "Agent limits are outside the supported ranges. See config.example.toml.".into(),
            ));
        }
        if !(1..=20).contains(&config.web.max_results) {
            return Err(Error::Setup(
                "web.max_results must be positive and at most 10 (legacy values 11–20 are read as 10).".into(),
            ));
        }
        let m = &config.memory;
        if !(0..=4096).contains(&m.context_bytes)
            || !(1..=8).contains(&m.recall_limit)
            || !(64..=768).contains(&m.record_bytes)
            || !(1..=365).contains(&m.experience_days)
            || m.directory.as_ref().is_some_and(|path| !path.is_absolute())
        {
            return Err(Error::Setup(
                "Invalid memory limits or storage directory. See config.example.toml.".into(),
            ));
        }
        if [config.request_timeout_secs, config.turn_timeout_secs]
            .iter()
            .any(|s| !(1..=86400).contains(s))
        {
            return Err(Error::Setup(
                "Timeouts must be between 1 and 86400 seconds.".into(),
            ));
        }
        if config
            .automation
            .directory
            .as_ref()
            .is_some_and(|path| !path.is_absolute())
        {
            return Err(Error::Setup(
                "The automation directory must be an absolute path.".into(),
            ));
        }
        if !config.chatgpt.sol_defaults_applied {
            config.chatgpt.model = Some(NATIVE_MODEL.into());
            config.chatgpt.reasoning_effort = Some(NATIVE_EFFORT.into());
            config.chatgpt.sol_defaults_applied = true;
            config.save(path)?;
        }
        Ok(config)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(parent)?;
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        let mut saved = self.clone();
        saved.chatgpt.sol_defaults_applied = true;
        let data = toml::to_string_pretty(&saved)
            .map_err(|_| Error::Setup("Could not encode preferences.".into()))?;
        temp.write_all(data.as_bytes())?;
        temp.as_file().sync_all()?;
        temp.persist(path).map_err(|e| e.error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_defaults_create_and_migrate_configurations_once() {
        let dir = tempfile::tempdir().unwrap();
        for (name, legacy) in [
            ("new", None),
            (
                "missing-effort",
                Some("model = 'codex-model'\n[chatgpt]\nmodel = 'gpt-6.2-sol'\n"),
            ),
            (
                "legacy",
                Some(
                    "model = 'codex-model'\n[chatgpt]\nmodel = 'gpt-6.3-astra'\nreasoning_effort = 'high'\nhistory_turns = 4\n",
                ),
            ),
        ] {
            let path = dir.path().join(name);
            if let Some(legacy) = legacy {
                fs::write(&path, legacy).unwrap();
            }
            let config = Config::load(&path).unwrap();
            assert!(config.chatgpt.sol_defaults_applied);
            assert_eq!(config.chatgpt.model.as_deref(), Some(NATIVE_MODEL));
            assert_eq!(
                config.chatgpt.reasoning_effort.as_deref(),
                Some(NATIVE_EFFORT)
            );
            assert_eq!(config.model.as_deref(), legacy.map(|_| "codex-model"));
            if name == "legacy" {
                assert_eq!(config.chatgpt.history_turns, 4);
            }
            let persisted = fs::read_to_string(&path).unwrap();
            let reloaded = Config::load(&path).unwrap();
            assert_eq!(reloaded.chatgpt.model, config.chatgpt.model);
            assert_eq!(
                reloaded.chatgpt.reasoning_effort,
                config.chatgpt.reasoning_effort
            );
            assert_eq!(fs::read_to_string(&path).unwrap(), persisted);
        }
    }

    #[test]
    fn web_provider_modes_and_legacy_result_caps_deserialize() {
        let config: Config = toml::from_str("").unwrap();
        assert_eq!(config.web.search_provider, SearchProvider::Exa);
        assert_eq!(config.web.exa_mode, ExaMode::Auto);
        assert_eq!(config.web.result_limit(), 5);
        let config: Config =
            toml::from_str("[web]\nsearch_provider='brave'\nexa_mode='lite'\nmax_results=20")
                .unwrap();
        assert_eq!(config.web.search_provider, SearchProvider::Brave);
        assert_eq!(config.web.exa_mode, ExaMode::Lite);
        assert_eq!(config.web.result_limit(), 10);
        assert!(toml::from_str::<Config>("[web]\nexa_mode='deep'").is_err());
    }

    #[test]
    fn load_save_and_update_preferences() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p/config.toml");
        let mut c = Config::load(&path).unwrap();
        c.model = Some("example".into());
        c.save(&path).unwrap();
        c.reasoning_effort = Some("high".into());
        c.save(&path).unwrap();
        let saved = Config::load(&path).unwrap();
        assert_eq!(saved.model, c.model);
        assert_eq!(saved.reasoning_effort, c.reasoning_effort);
    }

    #[test]
    fn rejects_bad_configuration_without_echoing_values() {
        let file = tempfile::NamedTempFile::new().unwrap();
        for input in [
            "request_timeout_secs = 0",
            "provider = 'other'",
            "[chatgpt]\nhistory_turns = 65",
            "secret = 'private-value'",
            "model = [",
        ] {
            fs::write(file.path(), input).unwrap();
            assert!(
                !Config::load(file.path())
                    .unwrap_err()
                    .to_string()
                    .contains("private-value")
            );
        }
    }

    #[test]
    fn native_preferences_round_trip_independently_of_codex() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let mut cfg = Config {
            model: Some("codex-model".into()),
            ..Config::default()
        };
        cfg.chatgpt.model = Some("native-model".into());
        cfg.chatgpt.reasoning_effort = Some("medium".into());
        cfg.chatgpt.history_turns = 0;
        cfg.save(&path).unwrap();
        let saved = Config::load(&path).unwrap();
        assert_eq!(saved.model.as_deref(), Some("codex-model"));
        assert_eq!(saved.chatgpt.model.as_deref(), Some("native-model"));
        assert_eq!(saved.chatgpt.reasoning_effort.as_deref(), Some("medium"));
        assert_eq!(saved.chatgpt.history_turns, 0);
    }
}
