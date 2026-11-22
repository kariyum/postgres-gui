use iced::{
    Border, Element, Length, Theme, widget::{button, column, container, text},
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectionConfig {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub group: Option<String>,
    pub host: String,
    pub port: u16,
    pub user: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub password: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password_command: Option<String>,
    pub database: String,
}

#[derive(Clone, Debug)]
pub enum Message {
    Connect(ConnectionConfig),
    Reconnect(ConnectionConfig),
    Edit(ConnectionConfig),
    Duplicate(ConnectionConfig),
    Delete(ConnectionConfig),
}

impl ConnectionConfig {
    pub fn new(
        name: String,
        group: Option<String>,
        host: String,
        port: u16,
        user: String,
        password: String,
        password_command: Option<String>,
        database: String,
    ) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            name,
            group,
            host,
            port,
            user,
            password,
            password_command,
            database,
        }
    }

    fn view_context_menu(&self) -> Element<'_, Message> {
        container(column![
            context_button("Connect", Message::Connect(self.clone())),
            context_button("Reconnect", Message::Reconnect(self.clone())),
            context_button("Edit", Message::Edit(self.clone())),
            context_button("Duplicate", Message::Duplicate(self.clone())),
            context_button("Delete", Message::Delete(self.clone())),
        ])
        .width(150)
        .into()
    }

    pub fn view(&self) -> Element<'_, Message> {
        iced_aw::ContextMenu::new(
            button(
                column![
                    text(&self.name).size(14).font(iced::Font {
                        weight: iced::font::Weight::Bold,
                        ..iced::Font::DEFAULT
                    }),
                    text(format!("{}/{}", self.user, self.database))
                        .size(11)
                        .style(text::secondary)
                ]
                .spacing(2),
            )
            .on_press(Message::Connect(self.clone()))
            .padding([8, 12])
            .width(Length::Fill)
            .style(|theme: &Theme, status| {
                let palette = theme.palette();
                button::Style {
                    background: Some(if matches!(status, button::Status::Hovered) {
                        palette.background.weak.color.into()
                    } else {
                        palette.background.base.color.into()
                    }),
                    border: iced::Border::default()
                        .rounded(4)
                        .color(palette.background.weak.color)
                        .width(1.0),
                    text_color: palette.background.base.text,
                    ..Default::default()
                }
            }),
            || self.view_context_menu(),
        )
        .into()
    }
}

fn context_button(
    title: &str,
    msg: Message,
) -> button::Button<'_, Message, iced::Theme, iced::Renderer> {
    button(text(title).size(13))
        .padding([6, 12])
        .on_press(msg)
        .width(Length::Fill)
        .style(|_theme, _status| button::Style {
            border: Border::default().rounded(0),
            ..button::subtle(_theme, _status)
        })
}

impl Default for ConnectionConfig {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            name: String::from("Connection Name"),
            group: None,
            host: String::from("localhost"),
            port: 5432,
            user: String::from("postgres"),
            password: String::new(),
            password_command: None,
            database: String::from("postgres"),
        }
    }
}
