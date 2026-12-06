#[path = "../src/config.rs"]
#[allow(dead_code)]
mod config;
#[path = "../src/events.rs"]
#[allow(dead_code)]
mod events;
#[path = "../src/ui.rs"]
mod ui;

use events::{AuthenticationAgentEvent, AuthenticationUserEvent};
use tokio::sync::mpsc;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    gettextrs::setlocale(gettextrs::LocaleCategory::LcAll, "");
    let locale_path = std::env::var("POLKITZ_LOCALEDIR")
        .unwrap_or_else(|_| std::env!("POLKITZ_DEFAULT_LOCALE_DIR").into());
    gettextrs::bindtextdomain("polkitz", locale_path)?;
    gettextrs::textdomain("polkitz")?;

    let (agent_sender, agent_receiver) = mpsc::channel(32);
    let (user_sender, mut user_receiver) = mpsc::channel(32);
    let user = etc_passwd::Passwd::current_user()?
        .ok_or("could not find the current user")?
        .name
        .into_string()
        .map_err(|_| "current username is not valid UTF-8")?;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let message = if args.iter().any(|arg| arg == "--long") {
        "An application requires authorization to change system settings. ".repeat(15)
    } else {
        "An application requires authorization.".into()
    };
    let mut names = vec![user];
    if args.iter().any(|arg| arg == "--multiple") {
        names.push("administrator".into());
    }
    agent_sender.blocking_send(AuthenticationAgentEvent::Started {
        cookie: "preview".into(),
        message,
        names,
    })?;

    std::thread::spawn(move || {
        while let Some(event) = user_receiver.blocking_recv() {
            match event {
                AuthenticationUserEvent::ProvidedPassword { ref cookie, .. } => {
                    if agent_sender
                        .blocking_send(AuthenticationAgentEvent::AuthorizationRetry {
                            cookie: cookie.clone(),
                            retry_message: Some(
                                "Preview only: no authentication was attempted.".into(),
                            ),
                        })
                        .is_err()
                    {
                        break;
                    }
                }
                AuthenticationUserEvent::Canceled { .. } => std::process::exit(0),
            }
        }
    });

    ui::run(user_sender, agent_receiver, config::load_colors()?)?;
    Ok(())
}
