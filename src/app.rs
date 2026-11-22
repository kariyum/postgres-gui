use std::time::Duration;

use anyhow::Context;
use iced::futures::SinkExt;
use iced::futures::channel::mpsc::Sender;
use iced::keyboard::key::Named;
use iced::widget::space::horizontal;
use iced::widget::{
    Column, Row, button, column, container, mouse_area, row, rule, scrollable, svg, text,
};
use iced::widget::{pane_grid, space};
use iced::{Border, Color, Element, Length, Point, Task, Theme, alignment, border};
use iced::{Subscription, mouse, window};
use tracing::{error, info};
use uuid::Uuid;

use crate::components::agent_chat::{AgentChat, AgentChatMessage};
use crate::components::command_palette::{self, CommandPalette};
use crate::components::connection_config;
use crate::components::connection_dialog::{self, ConnectionDialog, DialogMessage};
use crate::components::editor::{self, Editor};
use crate::components::editor_config::EditorConfig;
use crate::components::provider_config::ProviderConfigMessage;
use crate::components::schema_explorer::{
    SchemaBrowserMessage, SchemaExplorer, SchemaExplorerMessage,
};
use crate::components::settings_dialog::{SettingsDialog, SettingsMessage};
use crate::core::agent_config::AgentConfig;
use crate::core::agent_tools::DatabaseKeeperMessage;
use crate::core::config_loader::{self, AppConfig};
use crate::core::configured_provider::{BaseProvider, ConfiguredProvider};
use crate::core::database_keeper::{self, DatabaseKeeper};
use crate::core::mcp_server::{self, McpServerStatus};
use crate::db;
use crate::types::{Schema, SchemaInfo};
use crate::widgets::palette::PaletteMessage;
use iced_aw::drop_down;

#[derive(Debug, Clone)]
pub enum Message {
    Close,
    Drag,
    DragResize(window::Direction),
    ConfigLoaded(AppConfig),
    SavePending,
    ToggleMaximize,
    PositionSaved(Option<Point>),
    RestorePosition,
    ZoomIn,
    ZoomOut,
    Noop,
    ToggleMenu,
    CloseMenu,
    AddConnection,
    WindowResized(window::Id),
    MaximizedQueried(bool),
    Settings(SettingsMessage),
    AgentChat(AgentChatMessage),
    OpenAiSettings,
    Resized(pane_grid::ResizeEvent),
    ToggleAgentMenu,
    CloseAgentMenu,
    AgentProviderSelected(ConfiguredProvider),
    ConnectionConfig(connection_config::Message),
    Editor(editor::Message),
    DialogMessage(DialogMessage),
    DatabaseKeeperReady(Sender<DatabaseKeeperMessage>),
    McpStatusChanged(McpServerStatus),
    CommandPalette(command_palette::Message),
    SchemaExplorer(SchemaExplorerMessage),
    OpenSchemaExplorer,
    ToggleSchemaExplorer,
    FetchSchema {
        connection: String,
        pool: sqlx::PgPool,
    },
    SchemaFetched {
        connection: String,
        result: Result<Vec<SchemaInfo>, String>,
    },
    SchemaLoaded {
        connection: String,
        result: Result<Schema, String>,
    },
    Escape,
}

#[derive(Debug)]
pub enum PaneKind {
    Main,
    AgentChat,
    SchemaExplorer,
}

#[derive(Debug)]
pub struct App {
    pub dialog: ConnectionDialog,
    pub settings: SettingsDialog,
    pub agent_config: AgentConfig,
    pub agent_chat: Option<AgentChat>,
    pub zoom_multiplier: u8,
    pub is_maximized: bool,
    pub saved_position: Option<Point>,
    pub menu_open: bool,
    pub agent_menu_open: bool,
    pub pending_save: bool,
    panes: pane_grid::State<PaneKind>,
    main_pane: pane_grid::Pane,
    side_pane: Option<pane_grid::Pane>,
    editor: Editor,
    database_keeper_actor_tx: Option<Sender<DatabaseKeeperMessage>>,
    config_loaded: bool,
    mcp_status: McpServerStatus,
    app_config: AppConfig,
    command_palette: CommandPalette,
    schema_explorer: SchemaExplorer,
}

impl Default for App {
    fn default() -> Self {
        let (pane, main_pane) = pane_grid::State::new(PaneKind::Main);
        Self {
            dialog: ConnectionDialog::default(),
            settings: SettingsDialog::default(),
            agent_config: AgentConfig::default(),
            agent_chat: None,
            zoom_multiplier: 0,
            is_maximized: false,
            saved_position: None,
            menu_open: false,
            agent_menu_open: false,
            pending_save: false,
            panes: pane,
            main_pane,
            side_pane: None,
            editor: Editor::default(),
            database_keeper_actor_tx: None,
            config_loaded: false,
            mcp_status: McpServerStatus::Stopped,
            app_config: AppConfig::default(),
            command_palette: CommandPalette::default(),
            schema_explorer: SchemaExplorer::default(),
        }
    }
}

impl App {
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::DatabaseKeeperReady(tx) => {
                self.database_keeper_actor_tx = Some(tx.clone());
                if !self.app_config.connections.is_empty() {
                    self.send_loaded_config(tx, self.app_config.connections.clone())
                } else {
                    Task::none()
                }
            }
            Message::McpStatusChanged(status) => {
                self.mcp_status = status;
                Task::none()
            }
            Message::Editor(editor::Message::NewRequested) => Task::done(Message::CommandPalette(
                command_palette::Message::ShowConnections {
                    connections: self.app_config.connections.clone(),
                    target: command_palette::ConnectionTarget::OpenQueryEditor,
                },
            )),
            Message::Editor(msg) => self.editor.update(msg).map(Message::Editor),
            Message::AddConnection => Task::done(Message::CloseMenu)
                .chain(Task::done(Message::DialogMessage(DialogMessage::OpenNew))),
            Message::ConfigLoaded(config) => {
                info!("Loaded config {:?}", config);
                self.config_loaded = true;
                self.app_config = config.clone();
                self.zoom_multiplier = config.zoom_multiplier;
                self.agent_config = config.agent_config.clone();
                let tx_opt = self.database_keeper_actor_tx.clone();
                Task::batch([
                    Task::done(Message::Settings(SettingsMessage::AgentConfig(
                        config.agent_config,
                    ))),
                    if let Some(tx) = tx_opt {
                        self.send_loaded_config(tx, config.connections)
                    } else {
                        Task::none()
                    },
                ])
            }
            Message::SavePending => {
                if self.pending_save {
                    self.pending_save = false;
                    self.save_config()
                } else {
                    Task::none()
                }
            }
            Message::ZoomIn => {
                self.zoom_multiplier += 1;
                self.pending_save = true;
                Task::none()
            }
            Message::ZoomOut => {
                if self.zoom_multiplier > 0 {
                    self.zoom_multiplier -= 1;
                }
                self.pending_save = true;
                Task::none()
            }
            Message::Close => iced::exit(),
            Message::Drag => window::latest().and_then(window::drag),
            Message::DragResize(direction) => {
                window::latest().and_then(move |id| window::drag_resize(id, direction))
            }
            Message::ToggleMaximize => {
                if self.is_maximized {
                    self.is_maximized = false;
                    window::latest()
                        .and_then(window::toggle_maximize)
                        .map(|()| Message::RestorePosition)
                } else {
                    self.is_maximized = true;
                    window::latest()
                        .and_then(window::position)
                        .map(Message::PositionSaved)
                }
            }
            Message::PositionSaved(pos) => {
                self.saved_position = pos;
                window::latest().and_then(window::toggle_maximize)
            }
            Message::RestorePosition => {
                self.saved_position.take();
                Task::none()
            }
            Message::Noop => Task::none(),
            Message::ToggleMenu => {
                self.menu_open = !self.menu_open;
                Task::none()
            }
            Message::CloseMenu => {
                self.menu_open = false;
                Task::none()
            }
            Message::OpenAiSettings => {
                self.menu_open = false;
                Task::done(Message::Settings(SettingsMessage::Open))
            }
            Message::WindowResized(id) => window::is_maximized(id).map(Message::MaximizedQueried),
            Message::MaximizedQueried(maximized) => {
                self.is_maximized = maximized;
                Task::none()
            }
            Message::Settings(msg) => {
                if let Some(agent_chat) = self.agent_chat.as_mut() {
                    if let SettingsMessage::AnthropicConfigMessage(
                        ProviderConfigMessage::ModelsFetched(Ok(ref models)),
                    ) = msg
                    {
                        let _ = agent_chat.update(AgentChatMessage::ModelsLoaded {
                            models: models.clone(),
                            base_provider: BaseProvider::Anthropic,
                        });
                    };
                    if let SettingsMessage::OpenCodeConfigMessage(
                        ProviderConfigMessage::ModelsFetched(Ok(ref models)),
                    ) = msg
                    {
                        let _ = agent_chat.update(AgentChatMessage::ModelsLoaded {
                            models: models.clone(),
                            base_provider: BaseProvider::OpenCode,
                        });
                    };
                }
                use crate::components::settings_dialog::Action;
                match self.settings.update(msg) {
                    Action::None => Task::none(),
                    Action::Run(task) => task.map(Message::Settings),
                    Action::SaveRequested {
                        config,
                        fetch_models,
                    } => {
                        self.agent_config = config;
                        Task::batch([self.save_config(), fetch_models.map(Message::Settings)])
                    }
                }
            }
            Message::AgentChat(msg) => {
                if let AgentChatMessage::ModelChanged(provider) = msg {
                    match provider.base_provider {
                        BaseProvider::Anthropic => {
                            self.agent_config.anthropic_config = Some(provider);
                        }
                        BaseProvider::OpenCode => {
                            self.agent_config.opencode_config = Some(provider);
                        }
                    }
                    self.save_config()
                } else if let Some(ref mut agent) = self.agent_chat {
                    agent.update(msg).map(Message::AgentChat)
                } else {
                    Task::none()
                }
            }
            Message::Resized(event) => {
                self.panes.resize(event.split, event.ratio);
                Task::none()
            }
            Message::ToggleAgentMenu => {
                if matches!(self.side_pane_kind(), Some(PaneKind::AgentChat)) {
                    self.close_side_pane();
                } else if self.agent_chat.is_some() {
                    self.open_side_pane(PaneKind::AgentChat);
                } else {
                    self.agent_menu_open = !self.agent_menu_open;
                }
                Task::none()
            }
            Message::CloseAgentMenu => {
                self.agent_menu_open = false;
                Task::none()
            }
            Message::AgentProviderSelected(mut provider) => {
                if let Some(ref tx) = self.database_keeper_actor_tx {
                    provider.available_models = match provider.base_provider {
                        BaseProvider::Anthropic => {
                            self.settings.anthropic_config.available_models.clone()
                        }
                        BaseProvider::OpenCode => {
                            self.settings.opencode_config.available_models.clone()
                        }
                    };

                    self.agent_chat = Some(AgentChat::new(provider, tx.clone()));
                    self.agent_menu_open = false;
                    self.open_side_pane(PaneKind::AgentChat);
                }
                Task::none()
            }
            Message::ConnectionConfig(msg) => match msg {
                connection_config::Message::Connect(cfg) => {
                    // maybe init a connection here for the default database? maybe add fetches databases to config for faster login and error out when database not found
                    if let Some(ref tx) = self.database_keeper_actor_tx {
                        Task::done(Message::Editor(editor::Message::Add(EditorConfig::new(
                            cfg,
                            tx.clone(),
                        ))))
                    } else {
                        Task::none()
                    }
                }
                connection_config::Message::Reconnect(cfg) => {
                    if let Some(mut tx) = self.database_keeper_actor_tx.clone() {
                        let name = cfg.name.clone();
                        Task::perform(
                            async move {
                                tx.send(DatabaseKeeperMessage::ConnectionAction(
                                    database_keeper::ConnectionAction::Reconnect { name },
                                ))
                                .await
                                .context("send reconnect to database keeper")
                            },
                            |res| {
                                if let Err(err) = res {
                                    tracing::error!("{err}");
                                }
                                Message::Noop
                            },
                        )
                    } else {
                        Task::none()
                    }
                }
                connection_config::Message::Edit(cfg) => {
                    Task::done(Message::DialogMessage(DialogMessage::OpenEdit(cfg)))
                }
                connection_config::Message::Duplicate(cfg) => {
                    let duplicated = connection_config::ConnectionConfig {
                        id: Uuid::new_v4().to_string(),
                        ..cfg
                    };
                    self.app_config.connections.push(duplicated.clone());
                    let names = self
                        .app_config
                        .connections
                        .iter()
                        .map(|c| c.name.clone())
                        .collect();
                    self.schema_explorer.sync_connections(names, None);
                    let config = self.app_config.clone();
                    let tx_opt = self.database_keeper_actor_tx.clone();
                    Task::batch([
                        if let Some(mut tx) = tx_opt {
                            Task::perform(
                                async move {
                                    tx.send(DatabaseKeeperMessage::ConnectionAction(
                                        database_keeper::ConnectionAction::Add {
                                            config: duplicated,
                                        },
                                    ))
                                    .await
                                    .context("send config to database keeper")
                                },
                                |res| {
                                    if let Err(err) = res {
                                        tracing::error!("{err}");
                                    }
                                    Message::Noop
                                },
                            )
                        } else {
                            Task::none()
                        },
                        Task::perform(
                            async move {
                                tokio::task::spawn_blocking(move || {
                                    config_loader::save_config(&config)
                                })
                                .await
                                .context("Failed to save config")
                                .flatten()
                                .map_err(|err| err.to_string())
                            },
                            |res| {
                                if let Err(err) = res {
                                    tracing::error!(err);
                                }
                                Message::Noop
                            },
                        ),
                    ])
                }
                connection_config::Message::Delete(config) => {
                    if let Some(index) = self
                        .app_config
                        .connections
                        .iter()
                        .position(|cfg| cfg.id == config.id)
                    {
                        self.app_config.connections.remove(index);
                    }
                    let names = self
                        .app_config
                        .connections
                        .iter()
                        .map(|c| c.name.clone())
                        .collect();
                    self.schema_explorer.sync_connections(names, None);
                    let tx_opt = self.database_keeper_actor_tx.clone();
                    Task::batch([
                        if let Some(mut tx) = tx_opt {
                            Task::perform(
                                async move {
                                    tx.send(DatabaseKeeperMessage::ConnectionAction(
                                        database_keeper::ConnectionAction::Delete { config },
                                    ))
                                    .await
                                    .context("send config to database keeper")
                                },
                                |res| {
                                    if let Err(err) = res {
                                        tracing::error!("{err}");
                                    }
                                    Message::Noop
                                },
                            )
                        } else {
                            Task::none()
                        },
                        self.save_config(),
                    ])
                }
            },
            Message::DialogMessage(connection_dialog::DialogMessage::DialogSaved(config)) => {
                // if exists update otherwise add
                let old_name = if let Some(index) = self
                    .app_config
                    .connections
                    .iter()
                    .position(|cfg| cfg.id == config.id)
                {
                    let old = self.app_config.connections[index].name.clone();
                    self.app_config.connections[index] = config.clone();
                    Some(old)
                } else {
                    self.app_config.connections.push(config.clone());
                    None
                };
                self.editor.update_connection(&config);
                let names = self
                    .app_config
                    .connections
                    .iter()
                    .map(|c| c.name.clone())
                    .collect();
                let renamed = old_name
                    .as_deref()
                    .filter(|old| *old != config.name.as_str())
                    .map(|old| (old, config.name.as_str()));
                self.schema_explorer.sync_connections(names, renamed);
                let tx_opt = self.database_keeper_actor_tx.clone();
                Task::batch([
                    if let Some(mut tx) = tx_opt {
                        Task::perform(
                            async move {
                                tx.send(DatabaseKeeperMessage::ConnectionAction(
                                    database_keeper::ConnectionAction::Add { config },
                                ))
                                .await
                                .context("send config to database keeper")
                            },
                            |res| {
                                if let Err(err) = res {
                                    tracing::error!("{err}");
                                }
                                Message::Noop
                            },
                        )
                    } else {
                        Task::none()
                    },
                    self.save_config(),
                ])
                .chain(Task::done(Message::DialogMessage(
                    connection_dialog::DialogMessage::DialogClose,
                )))
            }
            Message::DialogMessage(dialog_message) => self
                .dialog
                .update(dialog_message)
                .map(Message::DialogMessage),
            Message::CommandPalette(message) => match message {
                command_palette::Message::Event(event) => self.handle_command_palette_event(event),
                _ => self
                    .command_palette
                    .update(message)
                    .map(Message::CommandPalette),
            },
            Message::SchemaExplorer(SchemaExplorerMessage::Browser(
                SchemaBrowserMessage::SelectAllFrom {
                    schema,
                    table,
                    columns,
                },
            )) => {
                let query = format!(
                    "SELECT\n    {}\nFROM {}.{};",
                    columns.join(",\n    "),
                    schema,
                    table
                );
                match self.editor.write_query(&query) {
                    Some(task) => task.map(Message::Editor),
                    None => Task::none(),
                }
            }
            Message::SchemaExplorer(message) => {
                let connection_activated = matches!(
                    message,
                    SchemaExplorerMessage::ConnectionPalette(PaletteMessage::Activated(_))
                );
                let task = self
                    .schema_explorer
                    .update(message)
                    .map(Message::SchemaExplorer);
                if connection_activated && self.schema_explorer.is_browsing() {
                    self.open_side_pane(PaneKind::SchemaExplorer);
                }
                task
            }
            Message::OpenSchemaExplorer => self.open_schema_explorer(),
            Message::ToggleSchemaExplorer => {
                if matches!(self.side_pane_kind(), Some(PaneKind::SchemaExplorer)) {
                    self.close_side_pane();
                    Task::none()
                } else {
                    Task::done(Message::OpenSchemaExplorer)
                }
            }
            Message::FetchSchema { connection, pool } => Task::perform(
                async move { db::fetch_schema(&pool).await },
                move |result| Message::SchemaFetched { connection, result },
            ),
            Message::SchemaFetched { connection, result } => {
                if let Some(ref tx) = self.database_keeper_actor_tx {
                    let mut tx = tx.clone();
                    Task::perform(
                        async move {
                            tx.send(DatabaseKeeperMessage::SchemaFetched { connection, result })
                                .await
                                .context("send schema to database keeper")
                        },
                        |res| {
                            if let Err(err) = res {
                                error!("{err}");
                            }
                            Message::Noop
                        },
                    )
                } else {
                    Task::none()
                }
            }
            Message::SchemaLoaded { connection, result } => {
                if let Ok(schema) = &result {
                    self.editor.set_schema(&connection, schema);
                }
                self.schema_explorer
                    .update(SchemaExplorerMessage::SchemaLoaded { connection, result })
                    .map(Message::SchemaExplorer)
            }
            Message::Escape => {
                if self.schema_explorer.is_picking() {
                    Task::done(Message::SchemaExplorer(SchemaExplorerMessage::ClosePicker))
                } else {
                    Task::done(Message::CommandPalette(command_palette::Message::Hide))
                }
            }
        }
    }

    fn side_pane_kind(&self) -> Option<&PaneKind> {
        self.side_pane.and_then(|pane| self.panes.get(pane))
    }

    fn open_side_pane(&mut self, kind: PaneKind) {
        self.schema_explorer.close_picker();
        match self.side_pane {
            Some(pane) => {
                if let Some(state) = self.panes.get_mut(pane) {
                    *state = kind;
                }
            }
            None => {
                if let Some((pane, _split)) =
                    self.panes
                        .split(pane_grid::Axis::Vertical, self.main_pane, kind)
                {
                    self.side_pane = Some(pane);
                }
            }
        }
    }

    fn close_side_pane(&mut self) {
        self.schema_explorer.close_picker();
        if let Some(pane) = self.side_pane.take() {
            self.panes.close(pane);
        }
    }

    fn handle_command_palette_event(&mut self, event: command_palette::Event) -> Task<Message> {
        match event {
            command_palette::Event::ExploreSchema => self.open_schema_explorer(),
            command_palette::Event::ConnectionsRequested(target) => {
                Task::done(Message::CommandPalette(
                    command_palette::Message::ShowConnections {
                        connections: self.app_config.connections.clone(),
                        target,
                    },
                ))
            }
            command_palette::Event::ConnectionSelected(config) => self.open_query_editor(config),
            command_palette::Event::EditConnection(config) => {
                Task::done(Message::DialogMessage(DialogMessage::OpenEdit(config)))
            }
        }
    }

    fn open_query_editor(&mut self, config: connection_config::ConnectionConfig) -> Task<Message> {
        match self.database_keeper_actor_tx {
            Some(ref tx) => Task::done(Message::Editor(editor::Message::Add(EditorConfig::new(
                config,
                tx.clone(),
            )))),
            None => Task::none(),
        }
    }

    fn open_schema_explorer(&mut self) -> Task<Message> {
        self.menu_open = false;
        self.agent_menu_open = false;
        let names: Vec<String> = self
            .app_config
            .connections
            .iter()
            .map(|cfg| cfg.name.clone())
            .collect();
        let tx = self.database_keeper_actor_tx.clone();
        let task = self
            .schema_explorer
            .open(names, tx)
            .map(Message::SchemaExplorer);
        if self.schema_explorer.is_browsing() {
            self.open_side_pane(PaneKind::SchemaExplorer);
        }
        task
    }

    fn save_config(&self) -> Task<Message> {
        let mut config = self.app_config.clone();
        config.agent_config = self.agent_config.clone();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || config_loader::save_config(&config))
                    .await
                    .context("Background task failed")
                    .flatten()
            },
            |result| match result {
                Ok(()) => Message::Settings(SettingsMessage::Saved),
                Err(err) => {
                    error!("Got an error {}", err);
                    Message::Noop
                } // todo report saving error
            },
        )
    }

    fn send_loaded_config(
        &self,
        mut tx: Sender<DatabaseKeeperMessage>,
        configs: Vec<crate::components::connection_config::ConnectionConfig>,
    ) -> Task<Message> {
        Task::perform(
            async move {
                tx.send(DatabaseKeeperMessage::LoadedConfig { configs })
                    .await
                    .context("DatabaseKeeperActor failed on LoadedConfig message")
            },
            |result| {
                if let Err(err) = result {
                    error!("{err}")
                }
                Message::Noop
            },
        )
    }

    pub fn save_subscription(&self) -> Subscription<Message> {
        if self.pending_save {
            iced::time::every(Duration::from_millis(500)).map(|_| Message::SavePending)
        } else {
            Subscription::none()
        }
    }

    pub fn window_event_subscription(&self) -> Subscription<Message> {
        window::resize_events().map(|(id, _size)| Message::WindowResized(id))
    }

    pub fn database_keeper_subscription(&self) -> Subscription<Message> {
        struct DatabaseKeeperSub;
        Subscription::run_with(std::any::TypeId::of::<DatabaseKeeperSub>(), |_| {
            iced::stream::channel(
                1000,
                |mut output: iced::futures::channel::mpsc::Sender<Message>| async move {
                    let (tx, rx) = iced::futures::channel::mpsc::channel(1000);
                    let _ = output.try_send(Message::DatabaseKeeperReady(tx));
                    let mut actor = DatabaseKeeper::new(rx, output);
                    actor.run().await;
                },
            )
        })
    }

    pub fn mcp_server_subscription(&self) -> Subscription<Message> {
        if !self.config_loaded || !self.app_config.mcp_enabled {
            return Subscription::none();
        }
        let Some(tx) = self.database_keeper_actor_tx.clone() else {
            return Subscription::none();
        };

        let port = std::env::var("PGERU_MCP_PORT")
            .ok()
            .and_then(|v| v.parse::<u16>().ok())
            .unwrap_or(self.app_config.mcp_port);

        struct McpServerSub {
            port: u16,
            tx: Sender<DatabaseKeeperMessage>,
        }

        impl std::hash::Hash for McpServerSub {
            fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
                std::any::TypeId::of::<Self>().hash(state);
                self.port.hash(state);
            }
        }

        Subscription::run_with(McpServerSub { port, tx }, |data| {
            let port = data.port;
            let tx = data.tx.clone();
            iced::stream::channel(
                4,
                move |mut output: iced::futures::channel::mpsc::Sender<Message>| async move {
                    mcp_server::serve(tx, port, |status| {
                        let _ = output.try_send(Message::McpStatusChanged(status));
                    })
                    .await;
                    std::future::pending::<()>().await;
                },
            )
        })
    }

    pub fn view_footer(&self) -> Element<'_, Message> {
        let (dot_color, mcp_label) = match &self.mcp_status {
            McpServerStatus::Running => (crate::theme::SUCCESS, "MCP"),
            McpServerStatus::Error(_) => (crate::theme::DANGER, "MCP"),
            McpServerStatus::Stopped => (Color::from_rgb8(0x7c, 0x7c, 0x7c), "MCP"),
        };

        let mcp_indicator = row![
            container(space())
                .width(7)
                .height(7)
                .style(move |_theme: &Theme| container::Style {
                    background: Some(iced::Background::Color(dot_color)),
                    border: iced::Border::default().rounded(4),
                    ..Default::default()
                }),
            text(mcp_label).size(11),
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center);

        let agent_btn = button(
            svg(svg::Handle::from_memory(include_bytes!(
                "resources/sparkles.svg"
            )))
            .height(14)
            .width(14)
            .style(|_theme, _status| svg::Style {
                color: Some(Color::WHITE),
            }),
        )
        .on_press(Message::ToggleAgentMenu)
        .style(button::background);

        let menu_content = self.agent_menu_content_view();

        let dropdown = iced_aw::DropDown::new(agent_btn, menu_content, self.agent_menu_open)
            .on_dismiss(Message::CloseAgentMenu)
            .width(Length::Shrink)
            .offset(iced_aw::drop_down::Offset::new(0.0, 20.0))
            .alignment(drop_down::Alignment::TopEnd);

        let schema_btn = button(
            svg(svg::Handle::from_memory(include_bytes!(
                "resources/table.svg"
            )))
            .height(14)
            .width(14)
            .style(|_theme, _status| svg::Style {
                color: Some(Color::WHITE),
            }),
        )
        .on_press(Message::ToggleSchemaExplorer)
        .style(button::background);

        container(
            row![mcp_indicator, horizontal(), schema_btn, dropdown]
                .align_y(iced::Alignment::Center)
                .padding(iced::Padding {
                    left: 10.0,
                    right: 4.0,
                    top: 0.0,
                    bottom: 0.0,
                }),
        )
        .height(25)
        .into()
    }

    pub fn view(&self) -> Element<'_, Message> {
        let content_area = self.content_area();
        let dialog = self
            .view_command_palette()
            .or(self.view_connection_manager_dialog())
            .or(self.view_settings_dialog())
            .or(self.view_schema_picker());

        let layout = container(column![
            self.view_title_bar(),
            content_area,
            rule::horizontal(1.0),
            self.view_footer()
        ])
        .style(|_theme: &Theme| -> container::Style {
            container::Style::default()
                .background(iced::Background::Color(
                    _theme.palette().background.base.color,
                ))
                .border(iced::Border::default().rounded(12))
        });

        let content: Element<'_, Message> =
            iced::widget::stack![layout, dialog.unwrap_or(space().into())].into();

        if self.is_maximized {
            content.into()
        } else {
            add_window_resize_mouse_interactions(content)
        }
    }

    fn content_area(&self) -> Element<'_, Message> {
        pane_grid::PaneGrid::new(&self.panes, |_pane, state, _is_maximized| match state {
            PaneKind::Main => pane_grid::Content::new(self.view_main()),
            PaneKind::AgentChat => pane_grid::Content::new(row![
                rule::vertical(1),
                self.agent_chat
                    .as_ref()
                    .unwrap()
                    .view()
                    .map(Message::AgentChat)
            ]),
            PaneKind::SchemaExplorer => pane_grid::Content::new(row![
                rule::vertical(1),
                self.schema_explorer
                    .view_pane()
                    .map(Message::SchemaExplorer)
            ]),
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .spacing(0)
        .on_resize(5, |event| Message::Resized(event))
        .into()
    }

    fn view_settings_dialog(&self) -> Option<Element<'_, Message>> {
        self.settings.view().map(|dialog| {
            mouse_area(
                container(dialog.map(Message::Settings))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_x(iced::Alignment::Center)
                    .align_y(iced::Alignment::Center)
                    .style(|_: &Theme| iced::widget::container::Style {
                        background: Some(Color::from_rgba(0.0, 0.0, 0.0, 0.45).into()),
                        ..Default::default()
                    }),
            )
            .interaction(mouse::Interaction::Idle)
            .on_press(Message::Noop)
            .into()
        })
    }

    fn view_command_palette(&self) -> Option<Element<'_, Message>> {
        self.command_palette.view().map(|cmd| {
            container(cmd.map(Message::CommandPalette))
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(iced::Alignment::Center)
                .align_y(iced::Alignment::Start)
                .padding([100, 0])
                .into()
        })
    }

    fn view_connection_manager_dialog(&self) -> Option<Element<'_, Message>> {
        self.dialog.view().map(|dialog| {
            mouse_area(
                container(dialog.map(|msg| Message::DialogMessage(msg)))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_x(iced::Alignment::Center)
                    .align_y(iced::Alignment::Center)
                    .style(|_: &Theme| iced::widget::container::Style {
                        background: Some(Color::from_rgba(0.0, 0.0, 0.0, 0.45).into()),
                        ..Default::default()
                    }),
            )
            .interaction(mouse::Interaction::Idle)
            .on_press(Message::Noop)
            .into()
        })
    }

    fn view_schema_picker(&self) -> Option<Element<'_, Message>> {
        let picker = self
            .schema_explorer
            .view_picker()?
            .map(Message::SchemaExplorer);

        Some(
            container(picker)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(iced::Alignment::Center)
                .align_y(iced::Alignment::Start)
                .padding([100, 0])
                .into(),
        )
    }

    fn view_configs(&self) -> Element<'_, Message> {
        if self.app_config.connections.is_empty() {
            return container(
                button("Add Connection")
                    .on_press(Message::AddConnection)
                    .padding([8, 12])
                    .width(Length::Fill),
            )
            .width(Length::Fixed(400.0))
            .into();
        }

        let mut named_groups: Vec<(&str, Vec<&connection_config::ConnectionConfig>)> = Vec::new();
        let mut ungrouped: Vec<&connection_config::ConnectionConfig> = Vec::new();

        for cfg in &self.app_config.connections {
            match cfg.group.as_deref().map(str::trim).filter(|g| !g.is_empty()) {
                Some(group_name) => {
                    if let Some((_, items)) = named_groups
                        .iter_mut()
                        .find(|(name, _)| *name == group_name)
                    {
                        items.push(cfg);
                    } else {
                        named_groups.push((group_name, vec![cfg]));
                    }
                }
                None => ungrouped.push(cfg),
            }
        }

        let has_groups = !named_groups.is_empty();
        let mut groups: Vec<(Option<&str>, Vec<&connection_config::ConnectionConfig>)> =
            named_groups
                .into_iter()
                .map(|(name, items)| (Some(name), items))
                .collect();

        if !ungrouped.is_empty() {
            groups.push((has_groups.then_some("Ungrouped"), ungrouped));
        }

        let col_width = if groups.len() == 1 { 400.0 } else { 260.0 };

        let group_columns: Vec<Element<'_, Message>> = groups
            .into_iter()
            .map(|(title, items)| {
                let list = scrollable(
                    Column::from_vec(
                        items
                            .into_iter()
                            .map(|item| item.view().map(Message::ConnectionConfig))
                            .collect(),
                    )
                    .spacing(12),
                )
                .direction(scrollable::Direction::Vertical(
                    scrollable::Scrollbar::new().width(4).scroller_width(4),
                ));

                let mut col = Column::new().spacing(8).width(Length::Fixed(col_width));
                if let Some(title) = title {
                    col = col
                        .push(
                            text(title)
                                .size(13)
                                .font(iced::Font {
                                    weight: iced::font::Weight::Semibold,
                                    ..iced::Font::DEFAULT
                                })
                                .style(text::secondary),
                        )
                        .push(rule::horizontal(1));
                }
                col = col.push(container(list).height(Length::Fit.max(400.0)));
                col.into()
            })
            .collect();

        scrollable(
            Row::from_vec(group_columns)
                .spacing(20)
                .align_y(iced::Alignment::Start),
        )
        .direction(scrollable::Direction::Horizontal(
            scrollable::Scrollbar::new().width(4).scroller_width(4),
        ))
        .into()
    }

    fn view_welcome(&self) -> Element<'_, Message> {
        container(
            column![
                column![
                    text("pgeru").size(48).font(iced::Font {
                        weight: iced::font::Weight::Bold,
                        ..iced::Font::DEFAULT
                    }),
                    text("PostgreSQL client").size(18).style(text::secondary),
                ],
                container(rule::horizontal(1)).width(400),
                container(self.view_configs()).padding([0, 24]),
            ]
            .spacing(10)
            .align_x(iced::Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(iced::Alignment::Center)
        .align_y(iced::Alignment::Center)
        .into()
    }

    fn view_main(&self) -> Element<'_, Message> {
        let body: Element<Message> = if let Some(editor) = self.editor.view() {
            editor.map(Message::Editor)
        } else {
            self.view_welcome()
        };

        body.into()
    }

    fn view_title_bar(&self) -> Element<'_, Message> {
        let hamburger_btn = button(
            svg(svg::Handle::from_memory(include_bytes!(
                "resources/menu.svg"
            )))
            .height(16)
            .width(16)
            .style(|_theme, _status| svg::Style {
                color: Some(Color::WHITE),
            }),
        )
        .on_press(Message::ToggleMenu)
        .style(|_theme, _status| button::Style {
            background: Some(iced::Background::Color(Color::TRANSPARENT)),
            ..Default::default()
        });

        let title = text("pgeru").size(13).align_x(text::Alignment::Left);
        let menu_content = self.menu_content_view();

        let dropdown = iced_aw::DropDown::new(hamburger_btn, menu_content, self.menu_open)
            .on_dismiss(Message::CloseMenu)
            .offset(iced_aw::drop_down::Offset::new(0.0, 25.0))
            .width(250)
            .alignment(drop_down::Alignment::BottomStart);

        let close_button = button(
            svg(svg::Handle::from_memory(include_bytes!("resources/x.svg")))
                .height(16)
                .width(16)
                .style(|_theme, _status| svg::Style {
                    color: Some(Color::WHITE),
                }),
        )
        .on_press(Message::Close)
        .style(|_theme, _status| button::Style {
            background: Some(iced::Background::Color(Color::TRANSPARENT)),
            ..Default::default()
        });
        let draggable_area =
            mouse_area(row![dropdown, title, horizontal()].align_y(alignment::Vertical::Center))
                .on_press(Message::Drag)
                .on_double_click(Message::ToggleMaximize);

        container(column![
            row![draggable_area, close_button]
                .width(Length::Fill)
                .align_y(iced::Alignment::Center),
            rule::horizontal(1.0)
        ])
        .style(|theme: &Theme| container::Style {
            background: Some(iced::Background::Color(
                theme.palette().background.strong.color,
            )),
            ..Default::default()
        })
        .into()
    }

    pub fn key_press_handler(&self) -> Subscription<Message> {
        iced::event::listen_with(|event, _status, _window| match event {
            iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, modifiers, .. }) => {
                match (modifiers, key.as_ref()) {
                    (iced::keyboard::Modifiers::CTRL, iced::keyboard::Key::Character("=")) => {
                        Some(Message::ZoomIn)
                    }
                    (iced::keyboard::Modifiers::CTRL, iced::keyboard::Key::Character("-")) => {
                        Some(Message::ZoomOut)
                    }
                    (modifiers, iced::keyboard::Key::Character("p" | "P"))
                        if modifiers.control() && modifiers.shift() =>
                    {
                        Some(Message::CommandPalette(command_palette::Message::Toggle))
                    }
                    (
                        iced::keyboard::Modifiers::CTRL,
                        iced::keyboard::Key::Named(Named::Enter),
                    ) => Some(Message::Editor(editor::Message::RunQuery)),
                    (modifiers, iced::keyboard::Key::Character("f" | "F"))
                        if modifiers.control() && modifiers.shift() =>
                    {
                        Some(Message::Editor(editor::Message::FormatQuery))
                    }
                    (_, iced::keyboard::Key::Named(Named::Escape)) => Some(Message::Escape),
                    _ => None,
                }
            }
            _ => None,
        })
    }

    fn menu_content_view(&self) -> Element<'_, Message> {
        let menu_content = container(
            column![
                button(text("Add Connection").size(13))
                    .on_press(Message::AddConnection)
                    .padding([6, 12])
                    .width(Length::Fill)
                    .style(|_theme, _status| button::Style {
                        border: border::rounded(0.0),
                        ..button::subtle(_theme, _status)
                    }),
                button(text("Explore Schema").size(13))
                    .on_press(Message::OpenSchemaExplorer)
                    .padding([6, 12])
                    .width(Length::Fill)
                    .style(|_theme, _status| button::Style {
                        border: border::rounded(0.0),
                        ..button::subtle(_theme, _status)
                    }),
                button(text("Settings").size(13))
                    .on_press(Message::OpenAiSettings)
                    .padding([6, 12])
                    .width(Length::Fill)
                    .style(|_theme, _status| button::Style {
                        border: border::rounded(0.0),
                        ..button::subtle(_theme, _status)
                    }),
                button(text("About").size(13))
                    .on_press(Message::CloseMenu)
                    .padding([6, 12])
                    .width(Length::Fill)
                    .style(|_theme, _status| button::Style {
                        border: border::rounded(0.0),
                        ..button::subtle(_theme, _status)
                    }),
            ]
            .spacing(0),
        )
        .width(150)
        .style(|theme: &Theme| container::Style {
            background: Some(iced::Background::Color(
                theme.palette().background.strong.color,
            )),
            border: iced::Border::default().rounded(4),
            ..Default::default()
        });
        menu_content.into()
    }

    fn agent_menu_content_view(&self) -> Element<'_, Message> {
        let providers: Vec<&ConfiguredProvider> = [
            self.agent_config.anthropic_config.as_ref(),
            self.agent_config.opencode_config.as_ref(),
        ]
        .into_iter()
        .map(|maybe_provider| maybe_provider.filter(|provider| !provider.api_key.is_empty()))
        .flatten()
        .collect();

        let buttons: Vec<Element<'_, Message>> = providers
            .iter()
            .map(|provider| {
                button(text(provider.base_provider.to_string()).size(13))
                    .on_press(Message::AgentProviderSelected((*provider).clone()))
                    .width(Length::Fill)
                    .style(|_theme, _status| button::Style {
                        border: Border::default().rounded(0),
                        ..button::subtle(_theme, _status)
                    })
                    .into()
            })
            .collect();

        let menu_content = if buttons.is_empty() {
            container(text("No providers configured").size(13)).padding([6, 12])
        } else {
            container(column(buttons).spacing(0)).padding(0)
        };

        menu_content
            .width(100)
            .style(|theme: &Theme| container::Style {
                background: Some(iced::Background::Color(
                    theme.palette().background.weak.color,
                )),
                border: iced::Border::default().rounded(4),
                ..Default::default()
            })
            .into()
    }
}

fn add_window_resize_mouse_interactions(content: Element<'_, Message>) -> Element<'_, Message> {
    let h = Length::Fixed(6.0);
    iced::widget::stack![
        content,
        container(resize_handle(
            window::Direction::North,
            mouse::Interaction::ResizingVertically,
            Length::Fill,
            h,
        ))
        .width(Length::Fill)
        .height(h)
        .align_y(iced::Alignment::Start),
        container(resize_handle(
            window::Direction::South,
            mouse::Interaction::ResizingVertically,
            Length::Fill,
            h,
        ))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_y(iced::Alignment::End),
        container(resize_handle(
            window::Direction::West,
            mouse::Interaction::ResizingHorizontally,
            h,
            Length::Fill,
        ))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(iced::Alignment::Start),
        container(resize_handle(
            window::Direction::East,
            mouse::Interaction::ResizingHorizontally,
            h,
            Length::Fill,
        ))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(iced::Alignment::End),
        container(resize_handle(
            window::Direction::NorthWest,
            mouse::Interaction::ResizingDiagonallyDown,
            h,
            h,
        ))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(iced::Alignment::Start)
        .align_y(iced::Alignment::Start),
        container(resize_handle(
            window::Direction::NorthEast,
            mouse::Interaction::ResizingDiagonallyUp,
            h,
            h,
        ))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(iced::Alignment::End)
        .align_y(iced::Alignment::Start),
        container(resize_handle(
            window::Direction::SouthWest,
            mouse::Interaction::ResizingDiagonallyUp,
            h,
            h,
        ))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(iced::Alignment::Start)
        .align_y(iced::Alignment::End),
        container(resize_handle(
            window::Direction::SouthEast,
            mouse::Interaction::ResizingDiagonallyDown,
            h,
            h,
        ))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(iced::Alignment::End)
        .align_y(iced::Alignment::End),
    ]
    .into()
}

fn resize_handle(
    direction: window::Direction,
    interaction: mouse::Interaction,
    width: Length,
    height: Length,
) -> Element<'static, Message> {
    mouse_area(container("").width(width).height(height))
        .on_press(Message::DragResize(direction))
        .interaction(interaction)
        .into()
}
