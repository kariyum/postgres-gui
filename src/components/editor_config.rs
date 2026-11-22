use std::{sync::Arc, time::Duration};

use crate::core::agent_tools::{DatabaseKeeperMessage, ToolError};
use crate::core::table_export::{self, CopyFormat, ExportContext};
use crate::db;
use crate::types::{QueryResult, Schema};
use crate::{components::connection_config::ConnectionConfig, widgets};

use anyhow::Context;
use iced::futures::SinkExt;
use iced::futures::channel::mpsc::Sender;
use iced::widget::{operation, space};
use iced::{Alignment, border};
use iced::{
    Background, Color, Element, Length, Task, Theme,
    alignment,
    widget::{
        button, column, container, pane_grid, row, rule, svg, text, text_input,
    },
};
use iced_aw::drop_down;
use tokio::sync::oneshot;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EditorId(Uuid);

impl EditorId {
    pub fn id(&self) -> String {
        self.0.to_string()
    }
}

#[derive(Debug, Clone)]
pub struct EditorConfig {
    id: EditorId,
    config: ConnectionConfig,
    database: String,
    title: String,
    editor: widgets::sql_editor::Content,
    schema: Option<Arc<Schema>>,
    panes: pane_grid::State<PaneKind>,
    editor_pane: pane_grid::Pane,
    table_pane: Option<pane_grid::Pane>,
    result: Option<Arc<QueryResult>>,
    last_query: Option<String>,
    error: Option<String>,
    running: bool,
    copy_menu_open: bool,
    copy_feedback: Option<(u64, CopyFormat)>,
    copy_generation: u64,
    database_keeper: Sender<DatabaseKeeperMessage>,
}

#[derive(Debug, Clone)]
enum PaneKind {
    Editor,
    Table,
}

#[derive(Debug, Clone)]
pub enum Message {
    Select,
    Close,
    TitleChanged(String),
    FocusEditor,
    EditorAction(widgets::sql_editor::Action),
    SchemaReady(Arc<Schema>),
    Noop,
    ToolbarActions(ToolbarActions),
    Resized(pane_grid::ResizeEvent),
    QueryCompleted {
        result: Result<Arc<QueryResult>, String>,
    },
    PoolReady {
        pool: Result<sqlx::Pool<sqlx::Postgres>, crate::core::agent_tools::ToolError>,
        query: String,
    },
    ToggleCopyMenu,
    CloseCopyMenu,
    CopyTable(CopyFormat),
    CopyCompleted {
        generation: u64,
        format: CopyFormat,
        result: Result<(), String>,
    },
    ClearCopyFeedback(u64),
}

#[derive(Debug, Clone)]
pub enum ToolbarActions {
    RunQuery,
    FormatQuery,
    Reconnect,
}

impl EditorConfig {
    pub fn new(connection_config: ConnectionConfig, tx: Sender<DatabaseKeeperMessage>) -> Self {
        let (pane, editor_pane) = pane_grid::State::new(PaneKind::Editor);
        Self {
            id: EditorId(Uuid::new_v4()),
            database: connection_config.database.clone(),
            title: connection_config.database.clone(),
            config: connection_config,
            editor: widgets::sql_editor::Content::new(),
            schema: None,
            panes: pane,
            editor_pane,
            database_keeper: tx,
            table_pane: None,
            result: None,
            last_query: None,
            error: None,
            running: false,
            copy_menu_open: false,
            copy_feedback: None,
            copy_generation: 0,
        }
    }

    pub fn update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::Select => Task::none(),
            Message::Close => Task::none(),
            Message::TitleChanged(title) => {
                self.title = title;
                Task::none()
            }
            Message::FocusEditor => self.focus(),
            Message::EditorAction(action) => {
                self.apply_editor_action(action);
                Task::none()
            }
            Message::SchemaReady(schema) => {
                self.schema = Some(schema);
                Task::none()
            }
            Message::Noop => Task::none(),
            Message::ToolbarActions(toolbar_actions) => {
                tracing::info!("Got toolbar action {:?}", toolbar_actions);
                self.perform_toolbar_action(toolbar_actions)
            }
            Message::Resized(resize_event) => {
                self.panes.resize(resize_event.split, resize_event.ratio);
                Task::none()
            }
            Message::QueryCompleted { result } => {
                self.running = false;
                match result {
                    Ok(query_result) => self.result = Some(query_result),
                    Err(err) => self.error = Some(err),
                }
                Task::none()
            }
            Message::PoolReady { pool, query } => match pool {
                Ok(pool) => Task::perform(
                    async move { db::execute_query(&pool, &query).await },
                    |result| Message::QueryCompleted {
                        result: result.map(|r| Arc::new(r)),
                    },
                ),
                Err(err) => {
                    self.running = false;
                    self.error = Some(err.0);
                    Task::none()
                }
            },
            Message::ToggleCopyMenu => {
                self.copy_menu_open = !self.copy_menu_open;
                Task::none()
            }
            Message::CloseCopyMenu => {
                self.copy_menu_open = false;
                Task::none()
            }
            Message::CopyTable(format) => {
                self.copy_menu_open = false;
                let Some(result) = self.result.clone() else {
                    return Task::none();
                };
                if result.columns.is_empty() {
                    return Task::none();
                }

                self.copy_generation = self.copy_generation.wrapping_add(1);
                let generation = self.copy_generation;
                let database = self.database.clone();
                let query = self.last_query.clone();

                Task::future(async move {
                    tokio::task::spawn_blocking(move || {
                        let ctx = ExportContext {
                            database: &database,
                            query: query.as_deref(),
                        };
                        table_export::format_table(&result, format, &ctx)
                    })
                    .await
                    .map_err(|err| err.to_string())
                })
                .then(move |formatted| match formatted {
                    Ok(text) => iced::clipboard::write(text).map(move |res| {
                        Message::CopyCompleted {
                            generation,
                            format,
                            result: res.map_err(|err| format!("{err:?}")),
                        }
                    }),
                    Err(err) => Task::done(Message::CopyCompleted {
                        generation,
                        format,
                        result: Err(err),
                    }),
                })
            }
            Message::CopyCompleted {
                generation,
                format,
                result,
            } => match result {
                Ok(()) => {
                    self.copy_feedback = Some((generation, format));
                    Task::perform(
                        async move {
                            tokio::time::sleep(Duration::from_secs(2)).await;
                        },
                        move |()| Message::ClearCopyFeedback(generation),
                    )
                }
                Err(err) => {
                    tracing::error!("Failed to copy table to clipboard: {err}");
                    Task::none()
                }
            },
            Message::ClearCopyFeedback(generation) => {
                if matches!(self.copy_feedback, Some((g, _)) if g == generation) {
                    self.copy_feedback = None;
                }
                Task::none()
            }
        }
    }

    fn perform_toolbar_action(&mut self, msg: ToolbarActions) -> Task<Message> {
        match msg {
            ToolbarActions::RunQuery => {
                if self.table_pane.is_none() {
                    if let Some((pane, _split)) = self.panes.split(
                        pane_grid::Axis::Horizontal,
                        self.editor_pane,
                        PaneKind::Table,
                    ) {
                        self.table_pane = Some(pane);
                    }
                }

                self.running = true;
                self.result = None;
                self.error = None;
                self.copy_menu_open = false;
                self.copy_feedback = None;

                let (tx, rx) = oneshot::channel();
                let mut database_keeper_tx = self.database_keeper.clone();
                let database = self.config.name.clone();
                let query = self.editor.text();
                self.last_query = Some(query.clone());
                Task::perform(
                    async move {
                        if let Err(err) = database_keeper_tx
                            .send(DatabaseKeeperMessage::GetPool {
                                database_name: database,
                                respond: tx,
                            })
                            .await
                        {
                            tracing::error!("Failed to GetPool {err}");
                            Err(ToolError(String::from("Failed to GetPool {err}")))
                        } else {
                            rx.await
                                .context("Oneshot channel was dropped")
                                .map_err(|err| ToolError(err.to_string()))
                                .flatten()
                        }
                    },
                    |pool| Message::PoolReady { pool, query },
                )
            }
            ToolbarActions::FormatQuery => {
                let current = self.editor.text();
                let formatted = crate::core::sql_format::format_sql(&current);
                if formatted != current {
                    self.editor.set_completion(None);
                    self.editor.perform(widgets::sql_editor::Action::SelectAll);
                    self.editor
                        .perform(widgets::sql_editor::Action::Paste(formatted));
                }
                Task::none()
            }
            ToolbarActions::Reconnect => {
                let mut database_keeper_tx = self.database_keeper.clone();
                let name = self.config.name.clone();
                self.error = None;
                Task::perform(
                    async move {
                        if let Err(err) = database_keeper_tx
                            .send(DatabaseKeeperMessage::ConnectionAction(
                                crate::core::database_keeper::ConnectionAction::Reconnect { name },
                            ))
                            .await
                        {
                            tracing::error!("Failed to send Reconnect: {err}");
                        }
                    },
                    |()| Message::Noop,
                )
            }
        }
    }

    pub fn set_query(&mut self, query: &str) {
        self.editor = widgets::sql_editor::Content::with_text(query);
        self.editor.perform(widgets::sql_editor::Action::Move {
            motion: widgets::sql_editor::Motion::DocumentEnd,
            select: false,
        });
    }

    pub fn id(&self) -> EditorId {
        self.id
    }

    /// Applies an editor action, then opens/updates/closes the suggestion popup.
    fn apply_editor_action(&mut self, action: widgets::sql_editor::Action) {
        use widgets::sql_editor::Action as A;

        enum Popup {
            Keep,
            Dismiss,
            Refresh { force: bool },
        }

        let popup = match &action {
            A::Type(text) => {
                if text
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == '_' || c == '.')
                {
                    Popup::Refresh { force: false }
                } else {
                    Popup::Dismiss
                }
            }
            A::Backspace | A::DeleteWord { .. } => {
                if self.editor.completion().is_some() {
                    Popup::Refresh { force: false }
                } else {
                    Popup::Keep
                }
            }
            A::RequestCompletion => Popup::Refresh { force: true },
            A::CompletionMove(_)
            | A::CompletionAccept
            | A::CompletionPick(_)
            | A::CompletionDismiss => Popup::Keep,
            _ => Popup::Dismiss,
        };

        self.editor.perform(action);

        match popup {
            Popup::Keep => {}
            Popup::Dismiss => self.editor.set_completion(None),
            Popup::Refresh { force } => {
                let completion = crate::core::sql_completion::suggest(
                    self.schema.as_deref(),
                    &self.editor,
                    force,
                );
                self.editor.set_completion(completion);
            }
        }
    }

    /// Fetches the schema used for suggestions (connects if needed).
    pub fn load_schema(&self) -> Task<Message> {
        let mut keeper = self.database_keeper.clone();
        let name = self.config.name.clone();
        Task::perform(
            async move {
                crate::core::database_keeper::get_schema(&mut keeper, &name)
                    .await
                    .ok()
            },
            |schema| match schema {
                Some(schema) => Message::SchemaReady(Arc::new(schema)),
                None => Message::Noop,
            },
        )
    }

    /// Uses `schema` for suggestions if it belongs to this editor's connection.
    pub fn set_schema(&mut self, connection: &str, schema: Arc<Schema>) {
        if self.config.name == connection {
            self.schema = Some(schema);
        }
    }

    /// Updates this editor's connection config if it matches by ID.
    pub fn update_connection(&mut self, config: &ConnectionConfig) {
        if self.config.id == config.id {
            if self.title == self.database {
                self.title = config.database.clone();
            }
            self.database = config.database.clone();
            self.config = config.clone();
            self.schema = None;
        }
    }

    fn display_name(&self) -> &str {
        let trimmed = self.title.trim();
        if trimmed.is_empty() {
            &self.database
        } else {
            trimmed
        }
    }

    pub fn view_header(&self, is_focused: bool) -> Element<'_, Message> {
        let close_btn = button(
            svg(svg::Handle::from_memory(include_bytes!(
                "../resources/x.svg"
            )))
            .height(14)
            .width(14),
        )
        .on_press(Message::Close)
        .height(Length::Fit)
        .width(Length::Fit)
        .padding([2, 2])
        .style(|theme: &Theme, status| {
            let palette = theme.palette();
            button::Style {
                background: if matches!(status, button::Status::Hovered) {
                    Some(palette.background.weaker.color.into())
                } else {
                    None
                },
                ..Default::default()
            }
        });
        let label = container(
            text(self.display_name())
                .wrapping(text::Wrapping::None)
                .ellipsis(text::Ellipsis::End)
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .clip(true);

        button(
            row![label, close_btn]
                .align_y(alignment::Alignment::Center)
                .spacing(6)
                .width(Length::Fill),
        )
        .on_press(Message::Select)
        .padding([6, 8])
        .width(Length::Fill)
        .style(move |theme, status| button::Style {
            border: iced::Border::default().width(0),
            background: if matches!(status, button::Status::Active) && !is_focused {
                Some(theme.palette().background.weakest.color.into())
            } else {
                button::background(theme, status).background
            },
            ..button::background(theme, status)
        })
        .into()
    }

    pub fn view(&self) -> Element<'_, Message> {
        pane_grid::PaneGrid::new(&self.panes, |_pane, state, _is_maximized| match state {
            PaneKind::Editor => pane_grid::Content::new(self.view_editor()),
            PaneKind::Table => pane_grid::Content::new(self.view_table()),
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .spacing(0)
        .on_resize(5, |event| Message::Resized(event))
        .into()
    }

    fn view_editor(&self) -> Element<'_, Message> {
        container(column![
            self.view_title_bar(),
            rule::horizontal(1),
            self.view_toolbar(),
            rule::horizontal(1),
            self.view_query_editor()
        ])
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    fn view_title_bar(&self) -> Element<'_, Message> {
        let title_input = text_input(&self.database, &self.title)
            .on_input(Message::TitleChanged)
            .on_submit(Message::FocusEditor)
            .size(14)
            .padding(0)
            .width(Length::Fill)
            .style(|theme: &Theme, status| {
                let mut base = text_input::default(theme, status);
                base.background = Background::Color(Color::TRANSPARENT);
                base.border = iced::Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 0.0.into(),
                };
                base
            });

        container(title_input)
            .padding([4, 8])
            .width(Length::Fill)
            .into()
    }

    fn view_toolbar(&self) -> Element<'_, Message> {
        let run_btn = button(
            row![
                svg(svg::Handle::from_memory(include_bytes!(
                    "../resources/play.svg"
                )))
                .height(12)
                .width(12),
                text("Run").size(12)
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        )
        .on_press(Message::ToolbarActions(ToolbarActions::RunQuery))
        .style(button::subtle);

        let format_btn = button(
            row![
                svg(svg::Handle::from_memory(include_bytes!(
                    "../resources/format.svg"
                )))
                .height(12)
                .width(12),
                text("Format").size(12)
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .on_press(Message::ToolbarActions(ToolbarActions::FormatQuery))
        .style(button::subtle);

        let reconnect_btn = button(text("Reconnect").size(12))
            .on_press(Message::ToolbarActions(ToolbarActions::Reconnect))
            .style(button::subtle);

        container(
            row![run_btn, format_btn, reconnect_btn]
                .spacing(4)
                .align_y(iced::Alignment::Center),
        )
        .padding([6, 4])
        .into()
    }

    fn view_query_editor(&self) -> Element<'_, Message> {
        container(
            widgets::sql_editor::SqlEditor::new(&self.editor, Message::EditorAction)
                .highlight_theme(iced::highlighter::Theme::Base16Eighties)
                .height(Length::Fill)
                .font(iced::Font::MONOSPACE)
                .size(14)
                .id(self.id.0.to_string()),
        )
        .style(|theme: &Theme| {
            let palette = theme.palette();
            iced::widget::container::Style {
                background: Some(palette.background.weakest.color.into()),
                border: iced::Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: iced::border::Radius::new(0),
                },
                text_color: Some(Color::from_rgb(1.0, 0.0, 0.0)),
                ..Default::default()
            }
        })
        .into()
    }

    fn view_table(&self) -> Element<'_, Message> {
        let content: Element<'_, Message> = if let Some(ref result) = self.result {
            if result.columns.is_empty() {
                container(text(&result.message).size(13).color(crate::theme::SUCCESS))
                    .padding(16)
                    .into()
            } else {
                column![
                    self.view_table_toolbar(result),
                    rule::horizontal(1),
                    widgets::table::Table::new(&result.columns, &result.rows),
                ]
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
            }
        } else if let Some(ref error) = self.error {
            container(text(error).size(13).color(crate::theme::DANGER))
                .padding(16)
                .into()
        } else if self.running {
            text("Running query...")
                .size(13)
                .style(text::secondary)
                .into()
        } else {
            container(
                text("Run a query to see results here.")
                    .size(13)
                    .style(text::secondary),
            )
            .padding(16)
            .into()
        };

        container(column![rule::horizontal(1), content])
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn view_table_toolbar<'a>(&'a self, result: &'a QueryResult) -> Element<'a, Message> {
        let copy_label = if self.copy_feedback.is_some() {
            text("Copied!").size(12).color(crate::theme::SUCCESS)
        } else {
            text("Copy").size(12)
        };

        let copy_btn = button(
            row![
                svg(svg::Handle::from_memory(include_bytes!(
                    "../resources/copy.svg"
                )))
                .height(12)
                .width(12),
                copy_label,
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .on_press(Message::ToggleCopyMenu)
        .padding([4, 8])
        .style(button::subtle);

        let copy_dropdown =
            iced_aw::DropDown::new(copy_btn, self.view_copy_menu(), self.copy_menu_open)
                .on_dismiss(Message::CloseCopyMenu)
                .width(Length::Shrink)
                .offset(drop_down::Offset::new(0.0, 4.0))
                .alignment(drop_down::Alignment::BottomEnd);

        container(
            row![
                text(&result.message).size(12).style(text::secondary),
                space::horizontal(),
                copy_dropdown,
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([4, 8])
        .width(Length::Fill)
        .into()
    }

    fn view_copy_menu(&self) -> Element<'_, Message> {
        let menu_item = |label: &'static str, format: CopyFormat| {
            button(text(label).size(12))
                .on_press(Message::CopyTable(format))
                .padding([6, 12])
                .width(Length::Fill)
                .style(|theme, status| button::Style {
                    border: border::rounded(0.0),
                    ..button::subtle(theme, status)
                })
        };

        container(
            column![
                menu_item("Copy as Markdown", CopyFormat::Markdown),
                menu_item("Copy as Plain Text", CopyFormat::PlainText),
                menu_item("Copy for AI / LLM", CopyFormat::Llm),
            ]
            .spacing(0),
        )
        .width(165)
        .style(|theme: &Theme| container::Style {
            background: Some(Background::Color(
                theme.palette().background.strong.color,
            )),
            border: iced::Border::default().rounded(4),
            ..Default::default()
        })
        .into()
    }

    pub fn focus(&self) -> Task<Message> {
        operation::focus(self.id().0.to_string())
    }
}
