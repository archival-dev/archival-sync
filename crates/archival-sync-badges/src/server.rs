use crate::NONE;
use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    sync::mpsc,
};

#[cfg(unix)]
const RETRY: std::time::Duration = std::time::Duration::from_secs(3);

type Status = Box<dyn Fn(&Path) -> Option<&'static str> + Send + Sync>;
type Show = Box<dyn Fn(&Path) + Send + Sync>;

pub struct Server {
    status: Status,
    show: Show,
    roots: Mutex<Vec<PathBuf>>,
    watchers: Mutex<Vec<mpsc::UnboundedSender<Arc<str>>>>,
}

fn status_line(status: Option<&str>, path: &Path) -> Option<String> {
    let path = path.to_str().filter(|path| !path.contains(['\n', '\t']))?;
    Some(format!("status\t{}\t{path}\n", status.unwrap_or(NONE)))
}

impl Server {
    /// A server that answers with what `status` gives for a path, and calls `show` when an
    /// extension asks for the app to be shown.
    pub fn new(
        status: impl Fn(&Path) -> Option<&'static str> + Send + Sync + 'static,
        show: impl Fn(&Path) + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Server {
            status: Box::new(status),
            show: Box::new(show),
            roots: Mutex::default(),
            watchers: Mutex::default(),
        })
    }

    /// Tells watchers which folders are synced.
    pub fn set_roots(&self, roots: &[PathBuf]) {
        let mut held = self.roots.lock().unwrap();
        if *held != roots {
            *held = roots.to_vec();
            self.tell(Self::roots_line(roots));
        }
    }

    /// Tells watchers, and on Windows the shell, the status `path` has now.
    pub fn changed(&self, path: &Path, status: Option<&str>) {
        if let Some(line) = status_line(status, path) {
            self.tell(line);
        }
        #[cfg(windows)]
        redraw(path);
    }

    fn roots_line(roots: &[PathBuf]) -> String {
        let paths = roots.iter().filter_map(|root| root.to_str());
        let fields: String = paths.map(|path| format!("\t{path}")).collect();
        format!("roots{fields}\n")
    }

    fn tell(&self, line: String) {
        let line: Arc<str> = line.into();
        let mut watchers = self.watchers.lock().unwrap();
        watchers.retain(|watcher| watcher.send(line.clone()).is_ok());
    }

    /// Answers extensions on the socket at `socket`, once the directory it is in exists.
    #[cfg(unix)]
    pub async fn serve(self: Arc<Self>, socket: PathBuf) -> io::Result<()> {
        let listener = loop {
            let _ = std::fs::remove_file(&socket);
            match tokio::net::UnixListener::bind(&socket) {
                Ok(listener) => break listener,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    tokio::time::sleep(RETRY).await
                }
                Err(error) => return Err(error),
            }
        };
        loop {
            let (stream, _) = listener.accept().await?;
            tokio::spawn(self.clone().talk(stream));
        }
    }

    /// Answers extensions on [`crate::pipe`].
    #[cfg(windows)]
    pub async fn serve(self: Arc<Self>) -> io::Result<()> {
        use tokio::net::windows::named_pipe::ServerOptions;
        let name = crate::pipe();
        let mut listening = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&name)?;
        loop {
            listening.connect().await?;
            let stream = std::mem::replace(&mut listening, ServerOptions::new().create(&name)?);
            tokio::spawn(self.clone().talk(stream));
        }
    }

    async fn talk(self: Arc<Self>, stream: impl AsyncRead + AsyncWrite) {
        let (read, mut write) = tokio::io::split(stream);
        let mut asked = BufReader::new(read).lines();
        let (watcher, mut told) = mpsc::unbounded_channel::<Arc<str>>();
        let mut watcher = Some(watcher);
        loop {
            let answer: Arc<str> = tokio::select! {
                line = asked.next_line() => {
                    let Ok(Some(line)) = line else { return };
                    match (line.split_once('\t'), &mut watcher) {
                        (Some(("status", path)), _) => {
                            let path = Path::new(path);
                            let Some(line) = status_line((self.status)(path), path) else {
                                continue;
                            };
                            line.into()
                        }
                        (Some(("show", path)), _) => {
                            (self.show)(Path::new(path));
                            continue;
                        }
                        (None, _) if line == "roots" => {
                            Self::roots_line(&self.roots.lock().unwrap()).into()
                        }
                        (None, watcher @ Some(_)) if line == "watch" => {
                            let roots = self.roots.lock().unwrap();
                            self.watchers.lock().unwrap().extend(watcher.take());
                            Self::roots_line(&roots).into()
                        }
                        _ => continue,
                    }
                }
                Some(line) = told.recv() => line,
            };
            if write.write_all(answer.as_bytes()).await.is_err() {
                return;
            }
        }
    }
}

#[cfg(windows)]
fn redraw(path: &Path) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_UPDATEITEM, SHCNF_PATHW};
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: `wide` is a NUL-terminated path that outlives the call.
    unsafe {
        SHChangeNotify(
            SHCNE_UPDATEITEM as i32,
            SHCNF_PATHW,
            wide.as_ptr().cast(),
            std::ptr::null(),
        )
    };
}
