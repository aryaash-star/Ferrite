//! A bounded request/reply channel to one initialized exporter JVM.
use crate::*;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{self, Receiver};

pub(crate) struct Worker {
    child: Child,
    input: ChildStdin,
    replies: Receiver<std::io::Result<String>>,
    worker_log: PathBuf,
    _workdir: exporters::WorkDir,
}

impl Worker {
    pub(crate) fn new(run: &Run, name: &str, classes: &Path, cp: &str) -> Result<Self, String> {
        let worker_log = run.local.join(format!("{name}-worker.log"));
        let log = run.log_file(&worker_log)?;
        let workdir = exporters::WorkDir::new(&run.local, &format!("worker-{name}"))?;
        let args = vec![
            "-Xmx2G".to_string(),
            "-cp".to_string(),
            format!(
                "{}{}{}",
                classes.display(),
                if cfg!(windows) { ";" } else { ":" },
                cp
            ),
            "dev.ferritelab.parity.PrepareWorker".to_string(),
        ];
        let mut child = java::command(&run.jdk.java)
            .args(java::BATCH_OPTIONS)
            .args(&args)
            // Vanilla's code logs relative to it (logs/): in an isolated workdir so parallel workers don't lock latest.log.
            .current_dir(workdir.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(log)
            .spawn()
            .map_err(|e| format!("Cannot start PrepareWorker ({}): {e}", args.join(" ")))?;
        let input = child.stdin.take().unwrap();
        let output = child.stdout.take().unwrap();
        let (send, replies) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            input,
            replies,
            worker_log,
            _workdir: workdir,
        })
    }

    pub(crate) fn run(&mut self, main: &str, args: &[String], log: &Path) -> Result<(), String> {
        let task = Value::Array(vec![
            Value::Str(arg(log)),
            Value::Str(main.into()),
            Value::Array(args.iter().cloned().map(Value::Str).collect()),
        ]);
        let attach_worker_log = |err: String| -> String {
            let body = fs::read_to_string(&self.worker_log).unwrap_or_default();
            if body.trim().is_empty() {
                err
            } else {
                format!("{err}\n--- {} ---\n{body}", self.worker_log.display())
            }
        };
        writeln!(self.input, "{}", pyjson::dumps(&task, &pyjson::COMPACT))
            .map_err(|e| attach_worker_log(e.to_string()))?;
        self.input
            .flush()
            .map_err(|e| attach_worker_log(e.to_string()))?;
        let reply = self
            .replies
            .recv_timeout(std::time::Duration::from_secs(3600))
            .map_err(|e| attach_worker_log(format!("Exporter JVM stopped or timed out: {e}")))?
            .map_err(|e| attach_worker_log(e.to_string()))?;
        match pyjson::loads(&reply)?.as_str() {
            Some("") => Ok(()),
            _ => Err(attach_worker_log(format!(
                "Exporter {main} failed ({reply})"
            ))),
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
