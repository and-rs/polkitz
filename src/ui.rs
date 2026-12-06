use std::sync::Arc;

use gettextrs::gettext;
use iced::advanced::{layout, widget::Tree};
use iced::futures::stream;
use iced::widget::{Space, button, column, container, pick_list, row, text, text_input};
use iced::{Border, Color, Element, Length, Subscription, Task, window};
use tokio::sync::{Mutex, mpsc};
use zeroize::Zeroize;

use crate::config::{self, Colors};
use crate::events::{AuthenticationAgentEvent, AuthenticationUserEvent};

const MAX_DIALOG_WIDTH: f32 = 460.0;
const MIN_INPUT_WIDTH: f32 = 200.0;

struct App {
    sender: mpsc::Sender<AuthenticationUserEvent>,
    receiver: Arc<Mutex<mpsc::Receiver<AuthenticationAgentEvent>>>,
    window: Option<window::Id>,
    cookie: Option<String>,
    message: String,
    names: Vec<String>,
    selected: Option<String>,
    password: String,
    status: Option<String>,
    authenticating: bool,
    colors: Colors,
    config_error: Option<String>,
}

#[derive(Clone)]
enum Message {
    Agent(AuthenticationAgentEvent),
    AgentDisconnected,
    Password(String),
    Identity(String),
    Confirm,
    Cancel,
    Close(window::Id),
    Opened(window::Id),
    ReloadColors,
}

impl std::fmt::Debug for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Password(_) => f.write_str("Password([redacted])"),
            Self::Agent(event) => f.debug_tuple("Agent").field(event).finish(),
            Self::AgentDisconnected => f.write_str("AgentDisconnected"),
            Self::Identity(name) => f.debug_tuple("Identity").field(name).finish(),
            Self::Confirm => f.write_str("Confirm"),
            Self::Cancel => f.write_str("Cancel"),
            Self::Close(id) => f.debug_tuple("Close").field(id).finish(),
            Self::Opened(id) => f.debug_tuple("Opened").field(id).finish(),
            Self::ReloadColors => f.write_str("ReloadColors"),
        }
    }
}

impl App {
    fn new(
        sender: mpsc::Sender<AuthenticationUserEvent>,
        receiver: mpsc::Receiver<AuthenticationAgentEvent>,
        colors: Colors,
    ) -> Self {
        Self {
            sender,
            receiver: Arc::new(Mutex::new(receiver)),
            window: None,
            cookie: None,
            message: String::new(),
            names: Vec::new(),
            selected: None,
            password: String::new(),
            status: None,
            authenticating: false,
            colors,
            config_error: None,
        }
    }

    fn close(&mut self) -> Task<Message> {
        self.password.zeroize();
        self.cookie = None;
        self.names.clear();
        self.selected = None;
        self.status = None;
        self.authenticating = false;
        match self.window.take() {
            Some(id) => window::close(id),
            None => Task::none(),
        }
    }

    fn send(&self, event: AuthenticationUserEvent) {
        if let Err(error) = self.sender.try_send(event) {
            tracing::error!(%error, "failed to send authentication response");
            std::process::exit(1);
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Agent(AuthenticationAgentEvent::Started {
                ref cookie,
                ref message,
                ref names,
            }) => {
                if self.cookie.is_some() {
                    return Task::none();
                }
                self.cookie = Some(cookie.clone());
                self.message = message.clone();
                self.selected = etc_passwd::Passwd::current_user()
                    .ok()
                    .flatten()
                    .and_then(|user| user.name.into_string().ok())
                    .filter(|name| names.contains(name))
                    .or_else(|| names.first().cloned());
                self.names = names.clone();
                let (id, task) = window::open(window::Settings {
                    size: self.dialog_size(),
                    resizable: false,
                    exit_on_close_request: false,
                    platform_specific: window::settings::PlatformSpecific {
                        application_id: "and_rs.polkitz".into(),
                        ..Default::default()
                    },
                    ..Default::default()
                });
                self.window = Some(id);
                task.map(Message::Opened)
            }
            Message::Agent(AuthenticationAgentEvent::Canceled { ref cookie })
            | Message::Agent(AuthenticationAgentEvent::AuthorizationSucceeded { ref cookie }) => {
                if self.cookie.as_ref() == Some(cookie) {
                    self.close()
                } else {
                    Task::none()
                }
            }
            Message::Agent(AuthenticationAgentEvent::AuthorizationRetry {
                ref cookie,
                ref retry_message,
            }) => {
                if self.cookie.as_ref() == Some(cookie) {
                    self.status = retry_message.clone();
                    self.authenticating = false;
                }
                self.window
                    .map_or_else(Task::none, |id| window::resize(id, self.dialog_size()))
            }
            Message::AgentDisconnected => {
                tracing::error!("authentication agent disconnected");
                std::process::exit(1);
            }
            Message::Password(password) => {
                self.password.zeroize();
                self.password = password;
                Task::none()
            }
            Message::Identity(name) => {
                self.selected = Some(name);
                Task::none()
            }
            Message::Confirm => {
                if !self.authenticating {
                    if let (Some(cookie), Some(username)) = (&self.cookie, &self.selected) {
                        let event = AuthenticationUserEvent::ProvidedPassword {
                            cookie: cookie.clone(),
                            username: username.clone(),
                            password: std::mem::take(&mut self.password),
                        };
                        self.send(event);
                        self.authenticating = true;
                        self.status = Some(gettext("Authenticating..."));
                    }
                }
                self.window
                    .map_or_else(Task::none, |id| window::resize(id, self.dialog_size()))
            }
            Message::Cancel | Message::Close(_) => {
                if let Some(cookie) = &self.cookie {
                    self.send(AuthenticationUserEvent::Canceled {
                        cookie: cookie.clone(),
                    });
                }
                self.close()
            }
            Message::Opened(_) => text_input::focus(text_input::Id::new("password")),
            Message::ReloadColors => {
                match config::load_colors() {
                    Ok(colors) => {
                        self.colors = colors;
                        self.config_error = None;
                    }
                    Err(error) => {
                        let error = format!("{error:#}");
                        if self.config_error.as_ref() != Some(&error) {
                            tracing::warn!(%error, "could not reload colors; keeping previous colors");
                        }
                        self.config_error = Some(error);
                    }
                }
                Task::none()
            }
        }
    }

    fn view(&self, _id: window::Id) -> Element<'_, Message> {
        self.dialog(false)
    }

    fn dialog_size(&self) -> iced::Size {
        let renderer = iced::Renderer::Secondary(iced_tiny_skia::Renderer::new(
            iced::Font::DEFAULT,
            iced::Pixels(16.0),
        ));
        let dialog = self.dialog(true);
        let widget = dialog.as_widget();
        let mut tree = Tree::new(widget);
        let limits = layout::Limits::new(
            iced::Size::ZERO,
            iced::Size::new(MAX_DIALOG_WIDTH, f32::INFINITY),
        );
        let size = widget.layout(&mut tree, &renderer, &limits).size();
        iced::Size::new(size.width.ceil(), size.height.ceil())
    }

    fn dialog(&self, measuring: bool) -> Element<'_, Message> {
        let colors = self.colors;
        let mut input = text_input(&gettext("Password"), &self.password)
            .id(text_input::Id::new("password"))
            .secure(true)
            .width(if measuring {
                Length::Fixed(MIN_INPUT_WIDTH)
            } else {
                Length::Fill
            })
            .padding(10)
            .style(move |_, status| text_input::Style {
                background: colors.control.into(),
                border: Border {
                    color: if status == text_input::Status::Focused {
                        colors.accent
                    } else {
                        colors.border
                    },
                    width: 1.0,
                    radius: 8.0.into(),
                },
                icon: colors.secondary_text,
                placeholder: colors.secondary_text,
                value: colors.text,
                selection: colors.accent.scale_alpha(0.3),
            });
        if !self.authenticating {
            input = input
                .on_input(Message::Password)
                .on_submit(Message::Confirm);
        }
        let mut confirm = button(text(gettext("Authenticate")))
            .padding([9, 22])
            .style(move |_, status| button_style(colors, true, status));
        if !self.authenticating && self.selected.is_some() {
            confirm = confirm.on_press(Message::Confirm);
        }
        let mut content = column![
            text(gettext("Authentication Required"))
                .size(21)
                .font(iced::Font {
                    weight: iced::font::Weight::Semibold,
                    ..iced::Font::DEFAULT
                })
                .color(colors.text),
            text(&self.message).size(14).color(colors.secondary_text),
            pick_list(
                self.names.as_slice(),
                self.selected.as_ref(),
                Message::Identity
            )
            .padding(10)
            .style(move |_, _| pick_list::Style {
                text_color: colors.text,
                placeholder_color: colors.secondary_text,
                handle_color: colors.secondary_text,
                background: colors.control.into(),
                border: Border {
                    color: colors.border,
                    width: 1.0,
                    radius: 8.0.into()
                },
            })
            .menu_style(move |_| iced::widget::overlay::menu::Style {
                background: colors.control.into(),
                border: Border {
                    color: colors.border,
                    width: 1.0,
                    radius: 8.0.into()
                },
                text_color: colors.text,
                selected_text_color: colors.accent_text,
                selected_background: colors.accent.into(),
            }),
        ]
        .spacing(14)
        .padding(iced::Padding {
            top: 28.0,
            right: 28.0,
            bottom: 0.0,
            left: 28.0,
        });
        if let Some(status) = &self.status {
            content = content
                .push(input)
                .push(text(status).size(13).color(colors.secondary_text));
        } else {
            content = content.push(input);
        }
        let body = container(content).height(if measuring {
            Length::Shrink
        } else {
            Length::Fill
        });
        let footer = row![
            Space::with_width(if measuring {
                Length::Shrink
            } else {
                Length::Fill
            }),
            button(text(gettext("Cancel")))
                .padding([9, 22])
                .style(move |_, status| button_style(colors, false, status))
                .on_press(Message::Cancel),
            confirm
        ]
        .spacing(10)
        .align_y(iced::Alignment::Center)
        .padding([16, 28]);
        container(column![body, footer])
            .width(if measuring {
                Length::Shrink
            } else {
                Length::Fill
            })
            .height(if measuring {
                Length::Shrink
            } else {
                Length::Fill
            })
            .style(move |_| container::Style {
                background: Some(colors.background.into()),
                text_color: Some(colors.text),
                ..Default::default()
            })
            .into()
    }

    fn subscription(&self) -> Subscription<Message> {
        let receiver = self.receiver.clone();
        let events = stream::unfold(receiver, |receiver| async move {
            let event = receiver.lock().await.recv().await;
            let message = match event {
                Some(event) => Message::Agent(event),
                None => Message::AgentDisconnected,
            };
            Some((message, receiver))
        });
        Subscription::batch([
            Subscription::run_with_id("agent-events", events),
            window::close_requests().map(Message::Close),
            iced::keyboard::on_key_press(|key, _| match key {
                iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape) => {
                    Some(Message::Cancel)
                }
                _ => None,
            }),
            iced::time::every(std::time::Duration::from_secs(1)).map(|_| Message::ReloadColors),
        ])
    }
}

pub fn run(
    sender: mpsc::Sender<AuthenticationUserEvent>,
    receiver: mpsc::Receiver<AuthenticationAgentEvent>,
    colors: Colors,
) -> iced::Result {
    iced::daemon("Authorize", App::update, App::view)
        .subscription(App::subscription)
        .run_with(move || (App::new(sender, receiver, colors), Task::none()))
}

fn button_style(colors: Colors, primary: bool, status: button::Status) -> button::Style {
    let background = if primary {
        colors.accent
    } else {
        colors.control
    };
    let background = if status == button::Status::Disabled {
        background.scale_alpha(0.5)
    } else if status == button::Status::Hovered {
        Color {
            a: 0.85,
            ..background
        }
    } else {
        background
    };
    button::Style {
        background: Some(background.into()),
        text_color: if primary {
            colors.accent_text
        } else {
            colors.text
        },
        border: Border {
            color: if primary {
                Color::TRANSPARENT
            } else {
                colors.border
            },
            width: 1.0,
            radius: 8.0.into(),
        },
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> (App, mpsc::Receiver<AuthenticationUserEvent>) {
        let (sender, user_events) = mpsc::channel(32);
        let (_agent_sender, receiver) = mpsc::channel(32);
        (App::new(sender, receiver, Colors::default()), user_events)
    }

    #[test]
    fn dialog_size_fits_content_and_wraps_long_prompts() {
        let (mut app, _) = app();
        app.message = "Authenticate".into();
        let short = app.dialog_size();
        app.message = "An application requires authorization. ".repeat(20);
        let long = app.dialog_size();
        assert!(short.width > 0.0 && short.height > 0.0);
        assert!(short.width <= MAX_DIALOG_WIDTH);
        assert!(long.width <= MAX_DIALOG_WIDTH);
        assert!(long.width > short.width);
        assert!(long.height > short.height);
        app.status = Some("Authentication failed. Please try again.".into());
        assert!(app.dialog_size().height > long.height);
    }

    fn start(app: &mut App, cookie: &str) {
        drop(
            app.update(Message::Agent(AuthenticationAgentEvent::Started {
                cookie: cookie.into(),
                message: "Authenticate".into(),
                names: vec!["alice".into(), "bob".into()],
            })),
        );
    }

    #[test]
    fn confirm_retry_and_success() {
        let (mut app, mut events) = app();
        start(&mut app, "request");
        drop(app.update(Message::Identity("bob".into())));
        drop(app.update(Message::Password("secret".into())));
        drop(app.update(Message::Confirm));
        assert!(app.authenticating);
        assert!(app.password.is_empty());
        assert!(matches!(
            events.try_recv().unwrap(),
            AuthenticationUserEvent::ProvidedPassword { ref cookie, ref username, ref password }
                if cookie == "request" && username == "bob" && password == "secret"
        ));
        drop(app.update(Message::Confirm));
        assert!(events.try_recv().is_err());

        drop(app.update(Message::Agent(
            AuthenticationAgentEvent::AuthorizationRetry {
                cookie: "request".into(),
                retry_message: Some("Try again".into()),
            },
        )));
        assert!(!app.authenticating);
        assert_eq!(app.status.as_deref(), Some("Try again"));
        drop(app.update(Message::Agent(
            AuthenticationAgentEvent::AuthorizationSucceeded {
                cookie: "request".into(),
            },
        )));
        assert!(app.cookie.is_none());
        assert!(app.window.is_none());
        assert!(app.status.is_none());
    }

    #[test]
    fn stale_agent_events_do_not_change_current_request() {
        let (mut app, _events) = app();
        start(&mut app, "current");
        drop(app.update(Message::Password("secret".into())));
        drop(app.update(Message::Confirm));
        drop(app.update(Message::Agent(
            AuthenticationAgentEvent::AuthorizationRetry {
                cookie: "old".into(),
                retry_message: Some("stale".into()),
            },
        )));
        drop(
            app.update(Message::Agent(AuthenticationAgentEvent::Canceled {
                cookie: "old".into(),
            })),
        );
        drop(app.update(Message::Agent(
            AuthenticationAgentEvent::AuthorizationSucceeded {
                cookie: "old".into(),
            },
        )));
        assert_eq!(app.cookie.as_deref(), Some("current"));
        assert!(app.authenticating);
        assert_ne!(app.status.as_deref(), Some("stale"));
    }

    #[test]
    fn cancel_clears_state_and_notifies_agent() {
        let (mut app, mut events) = app();
        start(&mut app, "request");
        drop(app.update(Message::Password("secret".into())));
        drop(app.update(Message::Cancel));
        assert!(matches!(
            events.try_recv().unwrap(),
            AuthenticationUserEvent::Canceled { ref cookie } if cookie == "request"
        ));
        assert!(app.password.is_empty());
        assert!(app.cookie.is_none());
        assert!(app.selected.is_none());
        assert!(app.names.is_empty());
        assert!(!app.authenticating);
    }
}
