use gettextrs::gettext;
use std::{collections::HashMap, process::Stdio, sync::Mutex as StdMutex};
use tokio::{
	io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
	net::UnixStream,
	process,
	sync::{Mutex, mpsc, watch},
};
use zbus::{interface, zvariant::Value};

use crate::{
	authority::{Identity, PolkitError, Result},
	config::SystemConfig,
	events::{AuthenticationAgentEvent, AuthenticationUserEvent},
};

#[derive(Debug)]
pub struct AuthenticationAgent {
	config: SystemConfig,
	sender: mpsc::Sender<AuthenticationAgentEvent>,
	receiver: Mutex<mpsc::Receiver<AuthenticationUserEvent>>,
	cancellations: StdMutex<HashMap<String, watch::Sender<bool>>>,
}

struct CancellationRegistration<'a> {
	agent: &'a AuthenticationAgent,
	cookie: &'a str,
}

impl Drop for CancellationRegistration<'_> {
	fn drop(&mut self) {
		self.agent.cancellations.lock().unwrap().remove(self.cookie);
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use std::{
		os::unix::fs::PermissionsExt,
		path::PathBuf,
		sync::{
			Arc,
			atomic::{AtomicUsize, Ordering},
		},
		time::Duration,
	};
	use tokio::time::timeout;

	struct TestDir(PathBuf);

	impl TestDir {
		fn new() -> Self {
			static NEXT: AtomicUsize = AtomicUsize::new(0);
			loop {
				let path = std::env::temp_dir().join(format!(
					"polkitz-{}-{}",
					std::process::id(),
					NEXT.fetch_add(1, Ordering::Relaxed)
				));
				match std::fs::create_dir(&path) {
					Ok(()) => return Self(path),
					Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
					Err(error) => panic!("failed to create test directory: {error}"),
				}
			}
		}
	}

	impl Drop for TestDir {
		fn drop(&mut self) {
			let _ = std::fs::remove_dir_all(&self.0);
		}
	}

	fn identity() -> Vec<Identity<'static>> {
		let uid = etc_passwd::Passwd::current_user().unwrap().unwrap().uid;
		vec![Identity {
			kind: "unix-user".into(),
			details: HashMap::from([("uid".into(), Value::U32(uid))]),
		}]
	}

	async fn running_agent(
		config: SystemConfig,
		username: &str,
	) -> (
		Arc<AuthenticationAgent>,
		mpsc::Sender<AuthenticationUserEvent>,
		mpsc::Receiver<AuthenticationAgentEvent>,
		tokio::task::JoinHandle<Result<()>>,
	) {
		let (sender, mut events) = mpsc::channel(10);
		let (user, receiver) = mpsc::channel(10);
		let agent = Arc::new(AuthenticationAgent::new(sender, receiver, config));
		let task_agent = agent.clone();
		let task = tokio::spawn(async move {
			task_agent
				.begin_authentication("", "", "", HashMap::new(), "active", identity())
				.await
		});
		assert!(matches!(
			events.recv().await,
			Some(AuthenticationAgentEvent::Started { .. })
		));
		user.send(AuthenticationUserEvent::ProvidedPassword {
			cookie: "active".into(),
			username: username.into(),
			password: "secret".into(),
		})
		.await
		.unwrap();
		(agent, user, events, task)
	}

	#[tokio::test]
	async fn queued_request_cancellation_does_not_interrupt_active_request() {
		let (sender, mut events) = mpsc::channel(10);
		let (user, receiver) = mpsc::channel(10);
		let agent = Arc::new(AuthenticationAgent::new(
			sender,
			receiver,
			SystemConfig::default(),
		));
		let active_agent = agent.clone();
		let active = tokio::spawn(async move {
			active_agent
				.begin_authentication("", "", "", HashMap::new(), "A", identity())
				.await
		});
		assert!(
			matches!(events.recv().await, Some(AuthenticationAgentEvent::Started { ref cookie, .. }) if cookie == "A")
		);
		let queued_agent = agent.clone();
		let queued = tokio::spawn(async move {
			queued_agent
				.begin_authentication("", "", "", HashMap::new(), "B", identity())
				.await
		});
		timeout(Duration::from_secs(2), async {
			while !agent.cancellations.lock().unwrap().contains_key("B") {
				tokio::task::yield_now().await;
			}
		})
		.await
		.unwrap();
		agent.cancel_authentication("B").await;
		assert!(matches!(
			timeout(Duration::from_secs(2), queued)
				.await
				.unwrap()
				.unwrap(),
			Err(PolkitError::Cancelled(_))
		));
		assert!(!active.is_finished());
		assert!(
			matches!(events.recv().await, Some(AuthenticationAgentEvent::Canceled { ref cookie }) if cookie == "B")
		);
		assert!(events.try_recv().is_err());
		user.send(AuthenticationUserEvent::Canceled { cookie: "A".into() })
			.await
			.unwrap();
		assert!(matches!(
			timeout(Duration::from_secs(2), active)
				.await
				.unwrap()
				.unwrap(),
			Err(PolkitError::Cancelled(_))
		));
		assert!(agent.cancellations.lock().unwrap().is_empty());
	}

	#[tokio::test]
	async fn cancellation_closes_socket_without_success() {
		use tokio::{io::AsyncReadExt, net::UnixListener};
		let dir = TestDir::new();
		let path = dir.0.join("socket");
		let listener = UnixListener::bind(&path).unwrap();
		let config = SystemConfig {
			socket_path: path.to_str().unwrap().into(),
			..SystemConfig::default()
		};
		let (agent, user, mut events, task) = running_agent(config, "user").await;
		let (mut stream, _) = listener.accept().await.unwrap();
		agent.cancel_authentication("other").await;
		user.send(AuthenticationUserEvent::Canceled {
			cookie: "active".into(),
		})
		.await
		.unwrap();
		assert!(matches!(
			timeout(Duration::from_secs(2), task)
				.await
				.unwrap()
				.unwrap(),
			Err(PolkitError::Cancelled(_))
		));
		let mut data = Vec::new();
		timeout(Duration::from_secs(2), stream.read_to_end(&mut data))
			.await
			.unwrap()
			.unwrap();
		assert!(stream.write_all(b"SUCCESS\n").await.is_err());
		assert!(events.try_recv().is_ok()); // unrelated cancellation notification
		assert!(events.try_recv().is_err());
	}

	#[tokio::test]
	async fn helper_failure_can_retry_then_succeed() {
		use tokio::net::UnixListener;
		let dir = TestDir::new();
		let path = dir.0.join("socket");
		let listener = UnixListener::bind(&path).unwrap();
		let config = SystemConfig {
			socket_path: path.to_str().unwrap().into(),
			..SystemConfig::default()
		};
		let (_agent, user, mut events, task) = running_agent(config, "user").await;
		let (mut stream, _) = listener.accept().await.unwrap();
		stream.write_all(b"FAILURE\n").await.unwrap();
		drop(stream);
		assert!(matches!(
			events.recv().await,
			Some(AuthenticationAgentEvent::AuthorizationRetry { .. })
		));
		user.send(AuthenticationUserEvent::ProvidedPassword {
			cookie: "active".into(),
			username: "user".into(),
			password: "correct".into(),
		})
		.await
		.unwrap();
		let (mut stream, _) = timeout(Duration::from_secs(2), listener.accept())
			.await
			.unwrap()
			.unwrap();
		stream.write_all(b"SUCCESS\n").await.unwrap();
		assert!(matches!(
			timeout(Duration::from_secs(2), task)
				.await
				.unwrap()
				.unwrap(),
			Ok(())
		));
		assert!(matches!(
			events.recv().await,
			Some(AuthenticationAgentEvent::AuthorizationSucceeded { .. })
		));
	}

	#[tokio::test]
	async fn authority_cancellation_kills_running_helper() {
		let dir = TestDir::new();
		let path = dir.0.join("helper");
		let pid_path = dir.0.join("pid");
		std::fs::write(
			&path,
			"#!/bin/sh\nprintf '%s' \"$$\" > \"$1\"\nexec sleep 60\n",
		)
		.unwrap();
		std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
		let config = SystemConfig {
			helper_path: path.to_str().unwrap().into(),
			socket_path: dir.0.join("socket").to_str().unwrap().into(),
			..SystemConfig::default()
		};
		let (agent, _user, mut events, task) =
			running_agent(config, pid_path.to_str().unwrap()).await;
		let pid = timeout(Duration::from_secs(2), async {
			loop {
				if let Ok(pid) = std::fs::read_to_string(&pid_path) {
					if !pid.is_empty() {
						break pid;
					}
				}
				tokio::task::yield_now().await;
			}
		})
		.await
		.unwrap();
		agent.cancel_authentication("active").await;
		assert!(matches!(
			timeout(Duration::from_secs(2), task)
				.await
				.unwrap()
				.unwrap(),
			Err(PolkitError::Cancelled(_))
		));
		assert!(matches!(
			events.recv().await,
			Some(AuthenticationAgentEvent::Canceled { .. })
		));
		timeout(Duration::from_secs(2), async {
			while std::path::Path::new(&format!("/proc/{pid}")).exists() {
				tokio::task::yield_now().await;
			}
		})
		.await
		.unwrap();
	}

	#[tokio::test]
	async fn rejects_unsupported_and_malformed_identities_without_opening_dialog() {
		let (sender, mut events) = mpsc::channel(1);
		let (_user_sender, receiver) = mpsc::channel(1);
		let agent = AuthenticationAgent::new(sender, receiver, SystemConfig::default());
		let identities = vec![Identity {
			kind: "unix-user".into(),
			details: HashMap::new(),
		}];

		assert!(matches!(
			agent
				.begin_authentication("", "", "", HashMap::new(), "cookie", identities)
				.await,
			Err(PolkitError::Failed(_))
		));
		assert!(events.try_recv().is_err());
	}
}

impl AuthenticationAgent {
	pub fn new(
		sender: mpsc::Sender<AuthenticationAgentEvent>,
		receiver: mpsc::Receiver<AuthenticationUserEvent>,
		config: SystemConfig,
	) -> Self {
		Self {
			sender,
			receiver: Mutex::new(receiver),
			cancellations: StdMutex::new(HashMap::new()),
			config,
		}
	}
}

#[interface(name = "org.freedesktop.PolicyKit1.AuthenticationAgent")]
impl AuthenticationAgent {
	async fn cancel_authentication(&self, cookie: &str) {
		tracing::debug!("received request to cancel authentication for {}", cookie);
		if let Some(sender) = self.cancellations.lock().unwrap().get(cookie) {
			sender.send_replace(true);
		}
		let _ = self
			.sender
			.send(AuthenticationAgentEvent::Canceled {
				cookie: cookie.to_owned(),
			})
			.await;
	}

	async fn begin_authentication(
		&self,
		action_id: &str,
		message: &str,
		icon_name: &str,
		details: HashMap<String, String>,
		cookie: &str,
		identities: Vec<Identity<'_>>,
	) -> Result<()> {
		tracing::info!("received request to authenticate");
		tracing::debug!(action_id = action_id, message = message, icon_name = icon_name, details = ?details, cookie = cookie, identities = ?identities);

		let mut names: Vec<String> = Vec::new();
		for identity in identities.iter() {
			if identity.kind == "unix-user" {
				let Some(Value::U32(uid)) = identity.details.get("uid") else {
					continue;
				};
				if let Ok(Some(u)) = etc_passwd::Passwd::from_uid(*uid) {
					if let Ok(n) = u.name.into_string() {
						names.push(n);
					}
				}
			}
		}

		if names.is_empty() {
			return Err(PolkitError::Failed(
				"No supported authentication identities found.".to_string(),
			));
		}

		let (cancel_sender, mut cancellation) = watch::channel(false);
		{
			let mut registrations = self.cancellations.lock().unwrap();
			if registrations.contains_key(cookie) {
				return Err(PolkitError::CancellationIdNotUnique(
					"Authentication cookie is already in use.".to_string(),
				));
			}
			registrations.insert(cookie.to_owned(), cancel_sender);
		}
		let _registration = CancellationRegistration {
			agent: self,
			cookie,
		};
		let mut receiver = tokio::select! {
			biased;
			_ = cancellation.changed() => return Err(PolkitError::Cancelled("Authentication cancelled.".to_string())),
			receiver = self.receiver.lock() => receiver,
		};
		tokio::select! {
			biased;
			_ = cancellation.changed() => return Err(PolkitError::Cancelled("Authentication cancelled.".to_string())),
			result = self.sender
			.send(AuthenticationAgentEvent::Started {
				cookie: cookie.to_string(),
				message: message.to_string(),
				names,
			}) => result.map_err(|_| PolkitError::Failed("Failed to send data.".to_string()))?,
		}

		loop {
			let event = tokio::select! {
				biased;
				_ = cancellation.changed() => return Err(PolkitError::Cancelled("Authentication cancelled.".to_string())),
				event = receiver.recv() => event.ok_or_else(|| {
					PolkitError::Failed("Failed to receive data. channel closed".to_string())
				})?,
			};
			match &event {
				AuthenticationUserEvent::Canceled { cookie: c } => {
					if c == cookie {
						return Err(PolkitError::Cancelled(
							"User cancelled the authentication.".to_string(),
						));
					}
				}
				AuthenticationUserEvent::ProvidedPassword {
					cookie: c,
					username: user,
					password: pw,
				} => {
					if c == cookie {
						let attempt = async {
							let mut stream = UnixStream::connect(&self.config.socket_path).await;

							let mut child_handle = None;
							let (reader, mut writer): (
								BufReader<Box<dyn tokio::io::AsyncRead + Unpin + Send>>,
								Box<dyn tokio::io::AsyncWrite + Unpin + Send>,
							) = if let Ok(stream) = &mut stream {
								let (read_half, mut write_half) = stream.split();

								write_half.write_all(user.as_bytes()).await?;
								write_half.write_all(b"\n").await?;
								write_half.write_all(cookie.as_bytes()).await?;
								write_half.write_all(b"\n").await?;

								(BufReader::new(Box::new(read_half)), Box::new(write_half))
							} else {
								let mut child = process::Command::new(&self.config.helper_path)
									.arg(user)
									.env("LC_ALL", "C")
									.kill_on_drop(true)
									.stdin(Stdio::piped())
									.stdout(Stdio::piped())
									.spawn()
									.map_err(|_| {
										PolkitError::Failed(
											"Failed to the spawn polkit authentication helper."
												.to_string(),
										)
									})?;

								let mut stdin = child.stdin.take().ok_or(PolkitError::Failed(
									"Child did not have stdin.".to_string(),
								))?;
								let stdout = child.stdout.take().ok_or(PolkitError::Failed(
									"Child did not have stdout.".to_string(),
								))?;

								stdin.write_all(cookie.as_bytes()).await?;
								stdin.write_all(b"\n").await?;

								child_handle = Some(child);
								(BufReader::new(Box::new(stdout)), Box::new(stdin))
							};

							let mut last_info: Option<String> = None;
							let mut failed = false;

							let mut lines = reader.lines();
							while let Some(line) = lines.next_line().await? {
								tracing::debug!("helper stdout: {}", line);
								if let Some(sliced) = line.strip_prefix("PAM_PROMPT_ECHO_OFF") {
									tracing::debug!("received request from helper: '{}'", sliced);
									if sliced.trim() == "Password:" {
										tracing::debug!("helper replied with request for password");
										writer.write_all(pw.as_bytes()).await?;
										writer.write_all(b"\n").await?;
									}
								} else if let Some(info) = line.strip_prefix("PAM_TEXT_INFO") {
									let msg = info.trim().to_string();
									tracing::debug!("helper replied with info: {}", msg);

									if msg.contains("minute") && msg.contains("unlock") {
										last_info = Some(msg);
									}
								} else if line.starts_with("FAILURE") {
									tracing::debug!("helper replied with failure.");
									failed = true;

									break;
								} else if line.starts_with("SUCCESS") {
									tracing::debug!("helper replied with success.");

									return Ok(None);
								}
							}
							drop(child_handle);
							if !failed {
								tracing::warn!("authentication helper closed without a result");
							}
							Ok::<Option<String>, PolkitError>(Some(last_info.unwrap_or_else(
								|| gettext("Authentication failed. Please try again."),
							)))
						};
						tokio::pin!(attempt);
						loop {
							tokio::select! {
								biased;
								_ = cancellation.changed() => return Err(PolkitError::Cancelled("Authentication cancelled.".to_string())),
								event = receiver.recv() => match event {
									Some(AuthenticationUserEvent::Canceled { cookie: ref c }) if c == cookie => {
										return Err(PolkitError::Cancelled("User cancelled the authentication.".to_string()));
									}
									None => return Err(PolkitError::Failed("Failed to receive data. channel closed".to_string())),
									_ => {}
								},
								result = &mut attempt => {
									match result? {
										None => {
											self.sender.send(AuthenticationAgentEvent::AuthorizationSucceeded { cookie: cookie.to_string() }).await.map_err(|_| PolkitError::Failed("Failed to send data.".to_string()))?;
											return Ok(());
										}
										Some(retry_message) => {
											self.sender.send(AuthenticationAgentEvent::AuthorizationRetry { cookie: cookie.to_string(), retry_message }).await.map_err(|_| PolkitError::Failed("Failed to send data.".to_string()))?;
											break;
										}
									}
								}
							}
						}
					}
				}
			}
		}
	}
}
