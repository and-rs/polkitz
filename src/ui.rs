use std::sync::Arc;

use gettextrs::gettext;
use iced::futures::stream;
use iced::widget::{button, column, container, pick_list, row, text, text_input};
use iced::{Element, Length, Subscription, Task, window};
use tokio::sync::{Mutex, mpsc};
use zeroize::Zeroize;

use crate::events::{AuthenticationAgentEvent, AuthenticationUserEvent};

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
        }
    }
}

impl App {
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
                    size: iced::Size::new(450.0, 300.0),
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
                Task::none()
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
                Task::none()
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
        }
    }

    fn view(&self, _id: window::Id) -> Element<'_, Message> {
        let mut input = text_input(&gettext("Password"), &self.password)
            .id(text_input::Id::new("password"))
            .secure(true);
        if !self.authenticating {
            input = input
                .on_input(Message::Password)
                .on_submit(Message::Confirm);
        }
        let mut confirm = button(text(gettext("Confirm")));
        if !self.authenticating && self.selected.is_some() {
            confirm = confirm.on_press(Message::Confirm);
        }
        let mut content = column![
            text(gettext("Authentication Required")).size(24),
            text(&self.message),
            pick_list(
                self.names.as_slice(),
                self.selected.as_ref(),
                Message::Identity
            ),
            input,
            row![
                button(text(gettext("Cancel"))).on_press(Message::Cancel),
                confirm
            ]
            .spacing(12),
        ]
        .spacing(16)
        .padding(24);
        if let Some(status) = &self.status {
            content = content.push(text(status));
        }
        container(content)
            .width(Length::Fill)
            .height(Length::Fill)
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
        ])
    }
}

pub fn run(
    sender: mpsc::Sender<AuthenticationUserEvent>,
    receiver: mpsc::Receiver<AuthenticationAgentEvent>,
) -> iced::Result {
    iced::daemon("Authorize", App::update, App::view)
        .subscription(App::subscription)
        .run_with(move || {
            (
                App {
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
                },
                Task::none(),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> (App, mpsc::Receiver<AuthenticationUserEvent>) {
        let (sender, user_events) = mpsc::channel(32);
        let (_agent_sender, receiver) = mpsc::channel(32);
        (
            App {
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
            },
            user_events,
        )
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
