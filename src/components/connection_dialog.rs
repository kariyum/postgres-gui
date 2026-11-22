use iced::widget::{Row, button, column, container, row, space, text};
use iced::{Color, Element, Length, Task, Theme};

use crate::components::connection_config::ConnectionConfig;
use crate::theme;
use crate::ui::input_field::{InputField, InputFieldMessage};

#[derive(Debug, Clone)]
pub struct ConnectionDialog {
    pub visible: bool,
    pub editing_id: Option<String>,
    pub cfg: ConnectionConfig,
    pub form: Form,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordMode {
    Static,
    Command,
}

#[derive(Debug, Clone)]
pub enum DialogMessage {
    DialogNameField(InputFieldMessage),
    DialogGroupField(InputFieldMessage),
    DialogHostField(InputFieldMessage),
    DialogPortField(InputFieldMessage),
    DialogUserField(InputFieldMessage),
    DialogPasswordMode(PasswordMode),
    DialogPasswordField(InputFieldMessage),
    DialogPasswordCommandField(InputFieldMessage),
    DialogDatabaseField(InputFieldMessage),
    DialogSave,
    DialogSaved(ConnectionConfig),
    DialogClose,
    OpenNew,
    OpenEdit(ConnectionConfig),
}

#[derive(Debug, Clone)]
pub struct Form {
    name: InputField,
    group: InputField,
    host: InputField,
    port: InputField,
    user: InputField,
    password_mode: PasswordMode,
    password: InputField,
    password_command: InputField,
    database: InputField,
}

impl Form {
    fn new(cfg: ConnectionConfig) -> Self {
        let has_command = cfg
            .password_command
            .as_deref()
            .is_some_and(|c| !c.trim().is_empty());

        Self {
            name: InputField::default()
                .placeholder(String::from("Connection Name"))
                .label(String::from("Connection Name"))
                .value(cfg.name.clone())
                .secure(false),

            group: InputField::default()
                .placeholder(String::from("Group (optional)"))
                .label(String::from("Group"))
                .value(cfg.group.unwrap_or_default()),

            host: InputField::default()
                .placeholder(String::from("localhost"))
                .label(String::from("Host"))
                .value(cfg.host.clone()),

            port: InputField::default()
                .placeholder(String::from("5432"))
                .label(String::from("Port"))
                .value(cfg.port.to_string().clone())
                .width(Length::Fixed(90.0)),

            user: InputField::default()
                .placeholder(String::from("postgres"))
                .label(String::from("User"))
                .value(cfg.user.clone()),

            password_mode: if has_command {
                PasswordMode::Command
            } else {
                PasswordMode::Static
            },

            password: InputField::default()
                .label(String::from("Password"))
                .value(cfg.password.clone())
                .secure(true),

            password_command: InputField::default()
                .placeholder(String::from("e.g. aws rds generate-db-auth-token ..."))
                .label(String::from("Password Command"))
                .value(cfg.password_command.unwrap_or_default())
                .secure(false),

            database: InputField::default()
                .placeholder(String::from("postgres_db"))
                .label(String::from("Database"))
                .value(cfg.database.clone()),
        }
    }
}

impl Default for ConnectionDialog {
    fn default() -> Self {
        let cfg = ConnectionConfig::default();
        Self {
            visible: false,
            editing_id: None,
            error: None,
            form: Form::new(cfg.clone()),
            cfg,
        }
    }
}

impl ConnectionDialog {
    fn open_new(&mut self) {
        *self = Self::default();
        self.visible = true;
    }

    fn open_edit(&mut self, cfg: ConnectionConfig) {
        self.visible = true;
        self.editing_id = Some(cfg.id.clone());
        self.error = None;
        self.cfg = cfg.clone();
        self.form = Form::new(cfg)
    }

    pub fn close(&mut self) {
        self.visible = false;
        self.editing_id = None;
        self.error = None;
    }

    /// Validate and build a ConnectionConfig; returns Err with message on failure.
    pub fn build_config(&self) -> Result<ConnectionConfig, String> {
        if self.form.name.value.trim().is_empty() {
            return Err("Connection name cannot be empty.".to_string());
        }
        if self.form.host.value.trim().is_empty() {
            return Err("Host cannot be empty.".to_string());
        }
        let port: u16 = self
            .form
            .port
            .value
            .trim()
            .parse()
            .map_err(|_| "Port must be a number.".to_string())?;
        if self.form.user.value.trim().is_empty() {
            return Err("User cannot be empty.".to_string());
        }
        if self.form.database.value.trim().is_empty() {
            return Err("Database cannot be empty.".to_string());
        }

        let group = {
            let trimmed = self.form.group.value.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        };

        let (password, password_command) = match self.form.password_mode {
            PasswordMode::Static => (self.form.password.value.clone(), None),
            PasswordMode::Command => {
                let cmd = self.form.password_command.value.trim();
                if cmd.is_empty() {
                    return Err("Password command cannot be empty.".to_string());
                }
                (String::new(), Some(cmd.to_string()))
            }
        };

        let mut cfg = ConnectionConfig::new(
            self.form.name.value.trim().to_string(),
            group,
            self.form.host.value.trim().to_string(),
            port,
            self.form.user.value.trim().to_string(),
            password,
            password_command,
            self.form.database.value.trim().to_string(),
        );

        if let Some(ref id) = self.editing_id {
            cfg.id = id.clone();
        }

        Ok(cfg)
    }

    pub fn view(&self) -> Option<Element<'_, DialogMessage>> {
        if !self.visible {
            return None;
        }

        let title_str = if self.editing_id.is_some() {
            "Edit Connection"
        } else {
            "New Connection"
        };

        let password_mode_toggle = row![
            button(text("Password").size(12))
                .on_press(DialogMessage::DialogPasswordMode(PasswordMode::Static))
                .padding([4, 10])
                .style(if self.form.password_mode == PasswordMode::Static {
                    iced::widget::button::primary
                } else {
                    iced::widget::button::secondary
                }),
            button(text("Command").size(12))
                .on_press(DialogMessage::DialogPasswordMode(PasswordMode::Command))
                .padding([4, 10])
                .style(if self.form.password_mode == PasswordMode::Command {
                    iced::widget::button::primary
                } else {
                    iced::widget::button::secondary
                }),
        ]
        .spacing(6);

        let password_input = match self.form.password_mode {
            PasswordMode::Static => self
                .form
                .password
                .view()
                .map(DialogMessage::DialogPasswordField),
            PasswordMode::Command => self
                .form
                .password_command
                .view()
                .map(DialogMessage::DialogPasswordCommandField),
        };

        let mut form = column![
            text(title_str).size(18),
            iced::widget::rule::horizontal(1),
            row![
                self.form.name.view().map(DialogMessage::DialogNameField),
                self.form.group.view().map(DialogMessage::DialogGroupField),
            ]
            .spacing(12),
            row![
                self.form.host.view().map(DialogMessage::DialogHostField),
                self.form.port.view().map(DialogMessage::DialogPortField),
            ]
            .spacing(12),
            self.form
                .database
                .view()
                .map(DialogMessage::DialogDatabaseField),
            self.form.user.view().map(DialogMessage::DialogUserField),
            column![password_mode_toggle, password_input].spacing(8),
        ]
        .spacing(14)
        .padding(24)
        .width(Length::Fixed(440.0));

        if let Some(ref err) = self.error {
            form = form.push(text(err.as_str()).size(13).color(theme::DANGER));
        }

        let actions: Row<DialogMessage> = row![
            space::horizontal(),
            button(text("Cancel").size(12))
                .on_press(DialogMessage::DialogClose)
                .padding([4, 8])
                .style(iced::widget::button::secondary),
            button(text("Save").size(12))
                .on_press(DialogMessage::DialogSave)
                .padding([4, 8]),
        ]
        .spacing(10);

        form = form.push(actions);
        Some(
            container(form)
                .style(|theme: &Theme| {
                    let palette = theme.palette();
                    container::Style {
                        background: Some(palette.background.base.color.into()),
                        border: iced::Border {
                            color: palette.background.strong.color,
                            width: 1.0,
                            radius: 10.0.into(),
                        },
                        shadow: iced::Shadow {
                            color: Color::from_rgba(0.0, 0.0, 0.0, 0.4),
                            offset: iced::Vector::new(0.0, 8.0),
                            blur_radius: 24.0,
                        },
                        ..Default::default()
                    }
                })
                .into(),
        )
    }

    pub fn update(&mut self, message: DialogMessage) -> Task<DialogMessage> {
        if !matches!(message, DialogMessage::DialogPasswordField(_)) {
            tracing::info!("{:?}", message);
        }
        match message {
            DialogMessage::DialogNameField(msg) => {
                self.form.name.update(msg);
                Task::none()
            }
            DialogMessage::DialogGroupField(msg) => {
                self.form.group.update(msg);
                Task::none()
            }
            DialogMessage::DialogHostField(msg) => {
                self.form.host.update(msg);
                Task::none()
            }
            DialogMessage::DialogPortField(msg) => {
                self.form.port.update(msg);
                Task::none()
            }
            DialogMessage::DialogUserField(msg) => {
                self.form.user.update(msg);
                Task::none()
            }
            DialogMessage::DialogPasswordMode(mode) => {
                self.form.password_mode = mode;
                self.error = None;
                Task::none()
            }
            DialogMessage::DialogPasswordField(msg) => {
                self.form.password.update(msg);
                Task::none()
            }
            DialogMessage::DialogPasswordCommandField(msg) => {
                self.form.password_command.update(msg);
                Task::none()
            }
            DialogMessage::DialogDatabaseField(msg) => {
                self.form.database.update(msg);
                Task::none()
            }
            DialogMessage::DialogSave => match self.build_config() {
                Err(e) => {
                    self.error = Some(e);
                    Task::none()
                }
                Ok(cfg) => Task::done(DialogMessage::DialogSaved(cfg)),
            },
            DialogMessage::DialogSaved(_) => Task::none(),
            DialogMessage::DialogClose => {
                self.close();
                Task::none()
            }
            DialogMessage::OpenNew => {
                self.open_new();
                Task::none()
            }
            DialogMessage::OpenEdit(cfg) => {
                self.open_edit(cfg);
                Task::none()
            }
        }
    }
}
