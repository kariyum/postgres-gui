use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Write};
use std::path::PathBuf;

use anyhow::Context;
use serde::{Deserialize, Serialize};

use crate::components::chat_msg::ChatMsg;
use crate::components::connection_config::ConnectionConfig;
use crate::core::agent_config::AgentConfig;
use crate::core::mcp_server::DEFAULT_MCP_PORT;

fn default_mcp_enabled() -> bool {
    true
}

fn default_mcp_port() -> u16 {
    DEFAULT_MCP_PORT
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub connections: Vec<ConnectionConfig>,
    #[serde(default)]
    pub zoom_multiplier: u8,
    #[serde(default)]
    pub agent_config: AgentConfig,
    #[serde(default = "default_mcp_enabled")]
    pub mcp_enabled: bool,
    #[serde(default = "default_mcp_port")]
    pub mcp_port: u16,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            connections: Vec::new(),
            zoom_multiplier: 0,
            agent_config: AgentConfig::default(),
            mcp_enabled: default_mcp_enabled(),
            mcp_port: default_mcp_port(),
        }
    }
}

pub fn config_path() -> Option<PathBuf> {
    let home = std::env::var("USERPROFILE")
        .ok()
        .or_else(|| std::env::var("HOME").ok())
        .map(PathBuf::from);
    home.map(|path| path.join(".config").join("pgeru").join("config.json"))
}

pub fn load_config() -> anyhow::Result<AppConfig> {
    if let Some(path) = config_path()
        && path.exists()
    {
        let file = File::open(&path).context("Failed to open file")?;
        let reader = BufReader::new(file);
        serde_json::from_reader(reader).context("Failed to deserialize")
    } else {
        Ok(AppConfig::default())
    }
}

pub fn save_config(config: &AppConfig) -> anyhow::Result<()> {
    let path = config_path().context("Could not determine home directory")?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).context("Failed to create directories")?;
    }
    let file = File::create(&path).context("Failed to create file")?;
    let writer = BufWriter::new(file);
    serde_json::to_writer_pretty(writer, config).context("Failed to serialize config")?;
    tracing::info!("written config");
    Ok(())
}

pub fn agent_sessions_config_path() -> Option<PathBuf> {
    let home = std::env::var("USERPROFILE")
        .ok()
        .or_else(|| std::env::var("HOME").ok())
        .map(PathBuf::from);
    home.map(|path| {
        path.join(".config")
            .join("pgeru")
            .join("agent_session.json")
    })
}

pub fn load_agent_session() -> anyhow::Result<Vec<ChatMsg>> {
    if let Some(path) = agent_sessions_config_path()
        && path.exists()
    {
        let file = File::open(&path).context("Failed to open file")?;
        let reader = BufReader::new(file);
        serde_json::from_reader(reader).context("Failed to deserialize")
    } else {
        Ok(vec![])
    }
}
