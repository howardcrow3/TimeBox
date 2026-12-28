use std::process::{Child, Command, Stdio};
use std::time::Duration;

/// The service, for one test.
pub struct Running(Option<Child>, pub String);

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(child) = &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Running {
    pub async fn new() -> Self {
        if let Ok(site) = std::env::var("SYNC_SITE") {
            return Self(None, site);
        }
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = free.local_addr().unwrap().to_string();
        drop(free);
        let site = format!("http://{at}");
        let child = Command::new(env!("CARGO_BIN_EXE_timebox-service"))
            .envs([("LISTEN", &at), ("SITE", &site)])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let s = Self(Some(child), site);
        for _ in 0..100 {
            if reqwest::get(format!("{}/health", s.1)).await.is_ok() {
                return s;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the service did not start");
    }
}
