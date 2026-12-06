use iced::widget::{button, column, container, pick_list, row, text, text_input};
use iced::{Element, Length, Task};

#[derive(Default)]
struct Preview {
    password: String,
    selected: Option<String>,
    status: Option<String>,
}

#[derive(Debug, Clone)]
enum Message {
    PasswordChanged(String),
    IdentitySelected(String),
    Confirm,
    Cancel,
}

fn update(state: &mut Preview, message: Message) -> Task<Message> {
    match message {
        Message::PasswordChanged(password) => state.password = password,
        Message::IdentitySelected(identity) => state.selected = Some(identity),
        Message::Confirm => {
            state.password.clear();
            state.status = Some("Preview only: no authentication was attempted.".into());
        }
        Message::Cancel => return iced::exit(),
    }
    Task::none()
}

fn view(state: &Preview) -> Element<'_, Message> {
    let identities = vec!["Preview user".to_string(), "Another user".to_string()];
    let mut content = column![
        text("Authentication Required").size(24),
        text("An application requires authorization."),
        pick_list(
            identities,
            state.selected.as_ref(),
            Message::IdentitySelected
        )
        .placeholder("Choose a user"),
        text_input("Password", &state.password)
            .secure(true)
            .on_input(Message::PasswordChanged)
            .on_submit(Message::Confirm),
        row![
            button("Cancel").on_press(Message::Cancel),
            button("Confirm").on_press(Message::Confirm),
        ]
        .spacing(12),
    ]
    .spacing(16)
    .padding(24);
    if let Some(status) = &state.status {
        content = content.push(text(status));
    }
    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn main() -> iced::Result {
    iced::application("Polkitz Preview", update, view)
        .window(iced::window::Settings {
            size: iced::Size::new(450.0, 300.0),
            resizable: false,
            platform_specific: iced::window::settings::PlatformSpecific {
                application_id: "and_rs.polkitz".into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .run()
}
