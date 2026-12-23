#![cfg(target_os = "linux")]

//! Exercise a browser's initial burst of parallel keep-alive connections.
use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    process::{Command, Stdio},
    time::Duration,
};

#[test]
fn idle_connections_do_not_block_startup_scripts() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let addr = TcpListener::bind("127.0.0.1:0")?.local_addr()?;
    let mut server = Command::new(env!("CARGO_BIN_EXE_edgeforager"))
        .env("HOME", dir.path())
        .env("EDGEFORAGER_HOME", dir.path())
        .env("PATH", "")
        .args(["dashboard", "--port", &addr.port().to_string()])
        .stdout(Stdio::piped())
        .spawn()?;
    let result = (|| -> anyhow::Result<()> {
        let mut ready = String::new();
        BufReader::new(server.stdout.take().unwrap()).read_line(&mut ready)?;
        anyhow::ensure!(ready.contains(&addr.to_string()), "dashboard did not start");
        let scripts = [
            "mo.js",
            "timeline.js",
            "reports.js",
            "validation.js",
            "research-status.js",
            "activity.js",
            "app.js",
        ];
        // Leave all connections open until the last response has arrived.
        let mut sockets = Vec::new();
        for _ in &scripts {
            sockets.push(TcpStream::connect(addr)?);
        }
        for (socket, script) in sockets.iter_mut().zip(scripts) {
            socket.set_read_timeout(Some(Duration::from_secs(2)))?;
            write!(socket, "GET /{script} HTTP/1.1\r\nHost: {addr}\r\n\r\n")?;
        }
        for (socket, script) in sockets.iter().zip(scripts) {
            let mut status = String::new();
            BufReader::new(socket).read_line(&mut status)?;
            anyhow::ensure!(status.starts_with("HTTP/1.1 200 "), "{script}: {status}");
        }
        Ok(())
    })();
    let _ = server.kill();
    server.wait()?;
    result
}
