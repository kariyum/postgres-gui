use iced::{
    Element, Length, Task,
    widget::{
        self, Column, button, column, container, operation, pane_grid, row, rule, scrollable,
        space, text,
    },
};

use crate::components::editor_config::{self, EditorConfig, EditorId};

#[derive(Debug, Clone)]
enum EditorPane {
    Tabs,
    Body,
}

#[derive(Debug, Clone)]
pub struct Editor {
    windows: Vec<EditorConfig>,
    focused: Option<EditorId>,
    panes: pane_grid::State<EditorPane>,
}

#[derive(Debug, Clone)]
pub enum Message {
    Add(EditorConfig),
    Close(EditorId),
    Focus(EditorId),
    NewRequested,
    RunQuery,
    FormatQuery,
    Resized(pane_grid::ResizeEvent),
    EditorConfigMessage(EditorId, editor_config::Message),
}

impl Default for Editor {
    fn default() -> Self {
        let (mut panes, tabs_pane) = pane_grid::State::new(EditorPane::Tabs);
        if let Some((_body_pane, split)) =
            panes.split(pane_grid::Axis::Vertical, tabs_pane, EditorPane::Body)
        {
            panes.resize(split, 0.16);
        }
        Self {
            windows: Vec::new(),
            focused: None,
            panes,
        }
    }
}

impl Editor {
    fn index_of(&self, id: EditorId) -> Option<usize> {
        self.windows.iter().position(|config| config.id() == id)
    }

    fn focused_window(&self) -> Option<&EditorConfig> {
        self.focused
            .and_then(|id| self.windows.iter().find(|config| config.id() == id))
            .or(self.windows.last())
    }

    pub fn view(&self) -> Option<Element<'_, Message>> {
        if self.windows.is_empty() {
            None
        } else {
            Some(
                container(self.view_editor())
                    .height(Length::Fill)
                    .width(Length::Fill)
                    .into(),
            )
        }
    }

    fn view_editor(&self) -> Element<'_, Message> {
        match self.focused_window() {
            Some(window) => {
                let id = window.id();
                pane_grid::PaneGrid::new(&self.panes, |_pane, kind, _is_maximized| match kind {
                    EditorPane::Tabs => pane_grid::Content::new(self.view_header()),
                    EditorPane::Body => pane_grid::Content::new(
                        row![
                            rule::vertical(1),
                            window
                                .view()
                                .map(move |msg| Message::EditorConfigMessage(id, msg))
                        ]
                        .spacing(0)
                        .height(Length::Fill)
                        .width(Length::Fill),
                    ),
                })
                .width(Length::Fill)
                .height(Length::Fill)
                .spacing(0)
                .on_resize(5, Message::Resized)
                .into()
            }

            None => {
                tracing::error!("Did not find EditorConfig in self.windows");
                space().into()
            }
        }
    }

    fn view_header(&self) -> Element<'_, Message> {
        let tabs = scrollable(
            Column::from_vec(
                self.windows
                    .iter()
                    .map(|window| {
                        let id = window.id();
                        window
                            .view_header(self.focused == Some(id))
                            .map(move |msg| Message::EditorConfigMessage(id, msg))
                            .into()
                    })
                    .collect(),
            )
            .spacing(1)
            .width(Length::Fill),
        )
        .direction(widget::scrollable::Direction::Vertical(
            widget::scrollable::Scrollbar::default(),
        ))
        .width(Length::Fill)
        .height(Length::Fill);

        let new_button = button(text("+").size(14))
            .on_press(Message::NewRequested)
            .padding([2, 8])
            .style(button::subtle);

        let top_bar = container(
            row![text("Tabs").size(12), space::horizontal(), new_button]
                .align_y(iced::Alignment::Center),
        )
        .padding([4, 8])
        .width(Length::Fill);

        container(column![top_bar, rule::horizontal(1), tabs].spacing(0))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|theme: &iced::Theme| {
                let palette = theme.palette();
                container::Style {
                    background: Some(palette.background.weakest.color.into()),
                    border: iced::Border::default().width(0),
                    ..Default::default()
                }
            })
            .into()
    }

    pub fn update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::Add(editor_config) => {
                let id = (&editor_config).id();
                let load_schema = editor_config
                    .load_schema()
                    .map(move |msg| Message::EditorConfigMessage(id, msg));
                self.windows.push(editor_config);
                Task::batch([self.focus_editor(id), load_schema])
            }
            Message::Close(id) => {
                if let Some(idx) = self.index_of(id) {
                    self.windows.remove(idx);
                    if self.focused == Some(id) {
                        let neighbour = if idx > 0 {
                            self.windows.get(idx - 1)
                        } else {
                            self.windows.get(idx)
                        };
                        self.focused = neighbour.map(|config| config.id());
                    }
                }
                Task::none()
            }
            Message::Focus(id) => {
                if self.index_of(id).is_some() {
                    self.focus_editor(id)
                } else {
                    Task::none()
                }
            }
            Message::NewRequested => Task::none(),
            Message::RunQuery => {
                if let Some(window) = self.focused_window() {
                    let id = window.id();
                    Task::done(Message::EditorConfigMessage(
                        id,
                        editor_config::Message::ToolbarActions(
                            editor_config::ToolbarActions::RunQuery,
                        ),
                    ))
                } else {
                    Task::none()
                }
            }
            Message::FormatQuery => {
                if let Some(window) = self.focused_window() {
                    let id = window.id();
                    Task::done(Message::EditorConfigMessage(
                        id,
                        editor_config::Message::ToolbarActions(
                            editor_config::ToolbarActions::FormatQuery,
                        ),
                    ))
                } else {
                    Task::none()
                }
            }
            Message::Resized(event) => {
                self.panes.resize(event.split, event.ratio);
                Task::none()
            }
            Message::EditorConfigMessage(id, msg) => match msg {
                editor_config::Message::Select => Task::done(Message::Focus(id)),
                editor_config::Message::Close => Task::done(Message::Close(id)),
                _ => {
                    if let Some(idx) = self.index_of(id) {
                        self.windows[idx]
                            .update(msg)
                            .map(move |msg| Message::EditorConfigMessage(id, msg))
                    } else {
                        Task::none()
                    }
                }
            },
        }
    }

    /// Shares a freshly loaded schema with every editor of that connection.
    pub fn set_schema(&mut self, connection: &str, schema: &crate::types::Schema) {
        let schema = std::sync::Arc::new(schema.clone());
        for window in &mut self.windows {
            window.set_schema(connection, schema.clone());
        }
    }

    /// Updates the connection config on every open editor tab matching `config.id`.
    pub fn update_connection(&mut self, config: &crate::components::connection_config::ConnectionConfig) {
        for window in &mut self.windows {
            window.update_connection(config);
        }
    }

    /// Replaces the query text of the focused editor. Returns `None` if no editor is open.
    pub fn write_query(&mut self, query: &str) -> Option<Task<Message>> {
        let id = self.focused_window()?.id();
        let idx = self.index_of(id)?;
        self.windows[idx].set_query(query);
        Some(self.focus_editor(id))
    }

    fn focus_editor(&mut self, editor_id: EditorId) -> Task<Message> {
        self.focused = Some(editor_id);
        operation::focus(editor_id.id())
    }
}
