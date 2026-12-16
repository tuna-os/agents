use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures_channel::oneshot;
use futures_util::future::{Either, select};
use serde_json::{Value, json};

use crate::error::{Error, ExitInfo};
use crate::events::Message;
use crate::launcher::Launcher;
use crate::protocol::{
    Account, Accounts, Frame, LogoutResult, Model, PROTOCOL_VERSION, Provider, Providers, Ready,
    Response, SessionState, UiAnswer, UiRequest, models_from,
};

/// Exit code 127: the shell's, and `flatpak-spawn`'s, "command not found".
const NOT_FOUND_EXIT: i32 = 127;
/// stderr lines kept for [`ExitInfo::stderr`].
const STDERR_LINES: usize = 20;
/// How long a closed client's omp gets to exit before it is killed.
const EXIT_GRACE: Duration = Duration::from_secs(3);

/// Timeouts for a [`Client`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// How long omp may take to write its `ready` frame. A cold start
    /// through `flatpak-spawn` takes a few seconds.
    pub ready_timeout: Duration,
    /// How long an ordinary command may take. `login` has none: it waits
    /// for the user.
    pub request_timeout: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            ready_timeout: Duration::from_secs(60),
            request_timeout: Duration::from_secs(30),
        }
    }
}

/// Something omp said that was not an answer to a command.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// An extension UI request. Dialogs must be answered with
    /// [`Client::respond`].
    Ui(UiRequest),
    /// Any other frame: agent and session events, for the chat.
    Other(Value),
    /// omp has exited. Always the last event.
    Exited(ExitInfo),
}

type Reply = Result<Response, Error>;

struct Inner {
    stdin: Mutex<Option<ChildStdin>>,
    child: Mutex<Child>,
    pending: Mutex<HashMap<String, oneshot::Sender<Reply>>>,
    exited: Mutex<Option<ExitInfo>>,
    next_id: AtomicU64,
    options: Options,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A connection to one omp process in RPC mode.
///
/// Cloning shares the connection. Blocking I/O runs on two threads of its
/// own (stdout and stderr readers), so every method is safe to call from a
/// UI main loop and every future can be polled by any executor, glib's
/// included. The process stops when [`Client::close`] is called or the last
/// clone is dropped.
#[derive(Clone)]
pub struct Client {
    inner: Arc<Inner>,
    events: async_channel::Receiver<Event>,
    ready: Ready,
    _guard: Arc<CloseOnDrop>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("ready", &self.ready)
            .finish_non_exhaustive()
    }
}

struct CloseOnDrop(Arc<Inner>);

impl Drop for CloseOnDrop {
    fn drop(&mut self) {
        close(&self.0);
    }
}

fn close(inner: &Arc<Inner>) {
    // Closing stdin is omp's orderly shutdown: pending dialogs are
    // rejected, and a `login` fails with "RPC client disconnected".
    lock(&inner.stdin).take();
    let inner = Arc::clone(inner);
    std::thread::spawn(move || {
        std::thread::sleep(EXIT_GRACE);
        if lock(&inner.exited).is_none() {
            let _ = lock(&inner.child).kill();
        }
    });
}

impl Client {
    /// Starts omp and waits for its `ready` frame.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] when there is no omp to start, [`Error::Exited`]
    /// when it ends before it is ready, [`Error::NoReady`] when it takes
    /// longer than [`Options::ready_timeout`], and
    /// [`Error::UnsupportedProtocol`] when it does not speak v1.
    pub async fn connect(launcher: &Launcher, options: Options) -> Result<Self, Error> {
        let mut command = launcher.command();
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|err| match err.kind() {
            std::io::ErrorKind::NotFound => Error::NotFound,
            _ => Error::Spawn(err),
        })?;
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            let _ = child.kill();
            return Err(Error::Spawn(std::io::Error::other(
                "omp's pipes were not opened",
            )));
        };
        let inner = Arc::new(Inner {
            stdin: Mutex::new(Some(stdin)),
            child: Mutex::new(child),
            pending: Mutex::new(HashMap::new()),
            exited: Mutex::new(None),
            next_id: AtomicU64::new(1),
            options,
        });
        let guard = Arc::new(CloseOnDrop(Arc::clone(&inner)));
        let (events_tx, events) = async_channel::unbounded();
        let (ready_tx, ready_rx) = oneshot::channel();
        let stderr_tail = Arc::new(Mutex::new(VecDeque::new()));
        spawn_stderr_reader(stderr, Arc::clone(&stderr_tail));
        spawn_stdout_reader(stdout, Arc::clone(&inner), events_tx, ready_tx, stderr_tail);

        let ready = match with_timeout(ready_rx, options.ready_timeout).await {
            Some(Ok(Ok(ready))) => ready,
            Some(Ok(Err(err))) => return Err(err),
            Some(Err(oneshot::Canceled)) => return Err(Error::NoReady),
            None => return Err(Error::NoReady),
        };
        if ready.protocol_version != PROTOCOL_VERSION {
            return Err(Error::UnsupportedProtocol(ready.protocol_version));
        }
        Ok(Self {
            inner,
            events,
            ready,
            _guard: guard,
        })
    }

    /// The `ready` frame omp started with.
    #[must_use]
    pub fn ready(&self) -> &Ready {
        &self.ready
    }

    /// The frames that are not answers. There is one stream per connection,
    /// shared by its clones: give it one reader.
    #[must_use]
    pub fn events(&self) -> async_channel::Receiver<Event> {
        self.events.clone()
    }

    /// How omp ended, once it has.
    #[must_use]
    pub fn exit_info(&self) -> Option<ExitInfo> {
        lock(&self.inner.exited).clone()
    }

    /// Sends a command and waits for its response, at most
    /// [`Options::request_timeout`]. `params` are merged into the command
    /// object next to `id` and `type`; pass `Value::Null` for none.
    ///
    /// # Errors
    ///
    /// When the command fails ([`Error::Failed`], [`Error::TooOld`], …),
    /// omp exits first, or no answer comes in time.
    pub async fn request(&self, kind: &str, params: Value) -> Result<Option<Value>, Error> {
        let timeout = Some(self.inner.options.request_timeout);
        self.request_with(kind, params, timeout).await
    }

    /// [`Client::request`] with an explicit timeout; `None` waits for as
    /// long as omp is running.
    ///
    /// # Errors
    ///
    /// As [`Client::request`].
    pub fn request_with(
        &self,
        kind: &str,
        params: Value,
        timeout: Option<Duration>,
    ) -> impl Future<Output = Result<Option<Value>, Error>> + 'static {
        let kind = kind.to_owned();
        let sent = self.send_command(&kind, params);
        async move {
            let (_, receiver) = sent?;
            finish(&kind, receiver, timeout).await
        }
    }

    fn send_command(
        &self,
        kind: &str,
        params: Value,
    ) -> Result<(String, oneshot::Receiver<Reply>), Error> {
        let id = format!(
            "agents-{}",
            self.inner.next_id.fetch_add(1, Ordering::Relaxed)
        );
        let mut command = json!({"id": id, "type": kind});
        if let (Value::Object(command), Value::Object(params)) = (&mut command, params) {
            command.extend(params);
        }
        let (tx, rx) = oneshot::channel();
        // Registered before the write, so a fast answer finds its receiver;
        // under the `exited` lock, so the reader cannot drain the table
        // between the check and the insert.
        {
            let exited = lock(&self.inner.exited);
            if let Some(info) = exited.as_ref() {
                return Err(Error::Exited(info.clone()));
            }
            lock(&self.inner.pending).insert(id.clone(), tx);
        }
        if let Err(err) = self.write_frame(&command) {
            lock(&self.inner.pending).remove(&id);
            return Err(err);
        }
        Ok((id, rx))
    }

    fn write_frame(&self, frame: &Value) -> Result<(), Error> {
        let mut line = frame.to_string();
        line.push('\n');
        let mut stdin = lock(&self.inner.stdin);
        let stdin = stdin
            .as_mut()
            .ok_or_else(|| Error::Write(std::io::ErrorKind::BrokenPipe.into()))?;
        stdin
            .write_all(line.as_bytes())
            .and_then(|()| stdin.flush())
            .map_err(Error::Write)
    }

    /// Answers a dialog from [`Event::Ui`].
    ///
    /// # Errors
    ///
    /// When omp's stdin is closed.
    pub fn respond(&self, request_id: &str, answer: &UiAnswer) -> Result<(), Error> {
        self.write_frame(&answer.to_frame(request_id))
    }

    /// Stops omp: closes its stdin, which ends it in order, and kills it if
    /// it has not exited a few seconds later.
    pub fn close(&self) {
        close(&self.inner);
    }

    /// The providers omp can sign in to.
    ///
    /// # Errors
    ///
    /// As [`Client::request`].
    pub async fn login_providers(&self) -> Result<Vec<Provider>, Error> {
        let data = self.request("get_login_providers", Value::Null).await?;
        decode::<Providers>("get_login_providers", data).map(|list| list.providers)
    }

    /// The credentials stored for a provider, active first.
    ///
    /// # Errors
    ///
    /// As [`Client::request`].
    pub async fn accounts(&self, provider_id: &str) -> Result<Vec<Account>, Error> {
        let data = self
            .request("get_logout_accounts", json!({"providerId": provider_id}))
            .await?;
        decode::<Accounts>("get_logout_accounts", data).map(|list| list.accounts)
    }

    /// Removes one stored credential.
    ///
    /// # Errors
    ///
    /// As [`Client::request`]; [`Error::Failed`] when the credential is no
    /// longer stored.
    pub async fn logout(
        &self,
        provider_id: &str,
        credential_id: u64,
    ) -> Result<LogoutResult, Error> {
        let data = self
            .request(
                "logout",
                json!({"providerId": provider_id, "credentialId": credential_id}),
            )
            .await?;
        match data {
            None => Ok(LogoutResult::default()),
            data => decode("logout", data),
        }
    }

    /// The models the signed-in providers offer.
    ///
    /// # Errors
    ///
    /// As [`Client::request`].
    pub async fn available_models(&self) -> Result<Vec<Model>, Error> {
        let data = self.request("get_available_models", Value::Null).await?;
        models_from(data.unwrap_or(Value::Null)).map_err(|source| Error::Decode {
            command: "get_available_models".into(),
            source,
        })
    }

    /// Sends a prompt. Resolves once omp has admitted it; the reply streams
    /// on [`Client::events`] and ends with `agent_end` and a
    /// `prompt_result` carrying the returned id.
    ///
    /// # Errors
    ///
    /// As [`Client::request`].
    pub fn prompt(&self, message: &str) -> impl Future<Output = Result<String, Error>> + 'static {
        let sent = self.send_command("prompt", json!({"message": message}));
        let timeout = self.inner.options.request_timeout;
        async move {
            let (id, receiver) = sent?;
            finish("prompt", receiver, Some(timeout)).await.map(|_| id)
        }
    }

    /// Stops the running reply.
    ///
    /// # Errors
    ///
    /// As [`Client::request`].
    pub async fn abort(&self) -> Result<(), Error> {
        self.request("abort", Value::Null).await.map(drop)
    }

    /// The session's state: its id, model and whether a reply streams.
    ///
    /// # Errors
    ///
    /// As [`Client::request`].
    pub async fn state(&self) -> Result<SessionState, Error> {
        let data = self.request("get_state", Value::Null).await?;
        decode("get_state", data)
    }

    /// Every message of the session, oldest first.
    ///
    /// # Errors
    ///
    /// As [`Client::request`].
    pub async fn messages(&self) -> Result<Vec<Message>, Error> {
        let data = self.request("get_messages", Value::Null).await?;
        Ok(data
            .as_ref()
            .and_then(|data| data.get("messages"))
            .and_then(Value::as_array)
            .map(|list| list.iter().filter_map(Message::from_value).collect())
            .unwrap_or_default())
    }

    /// Chooses the model for the session.
    ///
    /// # Errors
    ///
    /// As [`Client::request`].
    pub async fn set_model(&self, provider: &str, model_id: &str) -> Result<(), Error> {
        self.request(
            "set_model",
            json!({"provider": provider, "modelId": model_id}),
        )
        .await
        .map(drop)
    }

    /// Starts a new, empty session.
    ///
    /// # Errors
    ///
    /// As [`Client::request`]; [`Error::Cancelled`] when an extension
    /// vetoed it.
    pub async fn new_session(&self) -> Result<(), Error> {
        let data = self.request("new_session", Value::Null).await?;
        cancellation("new_session", data.as_ref())
    }

    /// Switches to the saved session with this id (see
    /// [`crate::sessions`]).
    ///
    /// # Errors
    ///
    /// As [`Client::new_session`].
    pub async fn switch_session(&self, session_id: &str) -> Result<(), Error> {
        let data = self
            .request("switch_session", json!({"sessionId": session_id}))
            .await?;
        cancellation("switch_session", data.as_ref())
    }

    /// Signs in to a provider. Resolves when sign-in ends; meanwhile
    /// [`Client::events`] carries the authorization URL
    /// ([`UiRequest::OpenUrl`]), progress, and prompts to answer.
    ///
    /// omp has no command that stops a sign-in, so cancelling is
    /// [`Client::close`]: give each sign-in a connection of its own.
    ///
    /// # Errors
    ///
    /// [`Error::NeedsTerminal`] for a provider omp only signs in to in its
    /// terminal UI, [`Error::Cancelled`] after [`Client::close`], and
    /// otherwise as [`Client::request`].
    pub fn login(&self, provider_id: &str) -> impl Future<Output = Result<(), Error>> + 'static {
        let future = self.request_with("login", json!({"providerId": provider_id}), None);
        async move { future.await.map(drop) }
    }
}

async fn finish(
    kind: &str,
    receiver: oneshot::Receiver<Reply>,
    timeout: Option<Duration>,
) -> Result<Option<Value>, Error> {
    let reply = match timeout {
        Some(timeout) => match with_timeout(receiver, timeout).await {
            Some(reply) => reply,
            None => {
                return Err(Error::Timeout {
                    command: kind.to_owned(),
                });
            }
        },
        None => receiver.await,
    };
    let response = reply.map_err(|_| Error::Exited(ExitInfo::default()))??;
    if response.success {
        Ok(response.data)
    } else {
        Err(Error::from_failure(
            kind,
            response.error.unwrap_or_default(),
            response.code,
        ))
    }
}

/// `new_session` and `switch_session` answer `{cancelled}`: an extension
/// may veto the change.
fn cancellation(command: &str, data: Option<&Value>) -> Result<(), Error> {
    if data
        .and_then(|data| data.get("cancelled"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return Err(Error::Failed {
            command: command.to_owned(),
            message: "An extension kept the current session.".to_owned(),
            code: None,
        });
    }
    Ok(())
}

fn decode<T: serde::de::DeserializeOwned>(command: &str, data: Option<Value>) -> Result<T, Error> {
    serde_json::from_value(data.unwrap_or(Value::Null)).map_err(|source| Error::Decode {
        command: command.to_owned(),
        source,
    })
}

async fn with_timeout<F: Future + Unpin>(future: F, timeout: Duration) -> Option<F::Output> {
    match select(future, futures_timer::Delay::new(timeout)).await {
        Either::Left((output, _)) => Some(output),
        Either::Right(((), _)) => None,
    }
}

fn spawn_stderr_reader(stderr: impl Read + Send + 'static, tail: Arc<Mutex<VecDeque<String>>>) {
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines() {
            let Ok(line) = line else { break };
            tracing::debug!(target: "omp", "{line}");
            let mut tail = lock(&tail);
            if tail.len() == STDERR_LINES {
                tail.pop_front();
            }
            tail.push_back(line);
        }
    });
}

fn spawn_stdout_reader(
    stdout: impl Read + Send + 'static,
    inner: Arc<Inner>,
    events: async_channel::Sender<Event>,
    ready: oneshot::Sender<Result<Ready, Error>>,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
) {
    std::thread::spawn(move || {
        let mut ready = Some(ready);
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if line.trim().is_empty() {
                continue;
            }
            match Frame::parse(&line) {
                Ok(Frame::Ready(frame)) => {
                    if let Some(ready) = ready.take() {
                        let _ = ready.send(Ok(frame));
                    }
                }
                Ok(Frame::Response(response)) => {
                    let waiter = response
                        .id
                        .as_ref()
                        .and_then(|id| lock(&inner.pending).remove(id));
                    match waiter {
                        Some(waiter) => {
                            let _ = waiter.send(Ok(response));
                        }
                        None => tracing::debug!(?response, "omp answered no pending command"),
                    }
                }
                Ok(Frame::Ui(request)) => {
                    let _ = events.send_blocking(Event::Ui(request));
                }
                Ok(Frame::Event(value)) => {
                    let _ = events.send_blocking(Event::Other(value));
                }
                Err(err) => tracing::warn!(%err, "omp wrote a line that is not a frame"),
            }
        }
        // stdout closed: omp is exiting. Reap it, then fail everything
        // still waiting with how it ended.
        lock(&inner.stdin).take();
        let status = lock(&inner.child).wait().ok();
        // The stderr reader may still be draining the last lines.
        std::thread::sleep(Duration::from_millis(50));
        let info = ExitInfo {
            code: status.and_then(|status| status.code()),
            stderr: lock(&stderr_tail)
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join("\n"),
        };
        let not_found = info.code == Some(NOT_FOUND_EXIT);
        let waiting: Vec<_> = {
            let mut exited = lock(&inner.exited);
            *exited = Some(info.clone());
            lock(&inner.pending).drain().map(|(_, tx)| tx).collect()
        };
        for waiter in waiting {
            let _ = waiter.send(Err(Error::Exited(info.clone())));
        }
        if let Some(ready) = ready.take() {
            let _ = ready.send(Err(if not_found {
                Error::NotFound
            } else {
                Error::Exited(info.clone())
            }));
        }
        let _ = events.send_blocking(Event::Exited(info));
    });
}
