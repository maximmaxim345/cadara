#![cfg(not(target_arch = "wasm32"))]

use desktop_mcp::transport::{BoundedInput, MAX_INPUT};
use tokio::io::AsyncReadExt;

#[tokio::test]
async fn stdio_validates_each_line_before_releasing_any_of_it() {
    let first = b"{\"first\":1}\r\n";
    for bad in [
        b"[]\n".to_vec(),
        b"not-json\n".to_vec(),
        b"{\"unfinished\":true}".to_vec(),
        b"{\"invalid\":\"\xff\"}\n".to_vec(),
        format!("{{\"nested\":{}0{}}}\n", "[".repeat(150), "]".repeat(150)).into_bytes(),
        format!("{{}}{}\n", " ".repeat(MAX_INPUT)).into_bytes(),
    ] {
        let bytes = [first.as_slice(), &bad].concat();
        let mut input = BoundedInput::new(bytes.as_slice());
        let mut out = Vec::new();
        assert!(input.read_to_end(&mut out).await.is_err());
        assert_eq!(out, first);
        assert_eq!(input.read_to_end(&mut out).await.unwrap(), 0);
    }
}

#[tokio::test]
async fn stdio_allows_fragmented_and_coalesced_lines_at_the_limit() {
    let bytes = format!("{{}}{}\n{{}}\n", " ".repeat(MAX_INPUT - 3)).into_bytes();
    let mut input = BoundedInput::new(bytes.as_slice());
    let mut out = vec![0; bytes.len()];
    for chunk in out.chunks_mut(5) {
        input.read_exact(chunk).await.unwrap();
    }
    assert_eq!(out, bytes);
    assert_eq!(input.read(&mut out).await.unwrap(), 0);
}

/// The length of a line with its newline, on stdin and to the window.
#[tokio::test]
async fn stdin_takes_a_line_of_64_kib_and_not_a_byte_more() {
    for (length, taken) in [(65_536, true), (65_537, false)] {
        let line = format!("{{}}{}\n", " ".repeat(length - 3)).into_bytes();
        let mut out = Vec::new();
        let read = BoundedInput::new(line.as_slice())
            .read_to_end(&mut out)
            .await;
        assert_eq!(read.is_ok(), taken, "{length}");
        assert_eq!(out.len(), if taken { length } else { 0 });
    }
}

#[test]
fn a_reply_of_2_mib_fits_and_not_a_byte_more() {
    let overhead = b"{\"text\":\"\"}\n".len();
    for (length, fits) in [(2_097_152, true), (2_097_153, false)] {
        let reply = serde_json::json!({"text":"x".repeat(length - overhead)});
        assert_eq!(desktop_mcp::transport::fits_reply(&reply), fits, "{length}");
    }
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod local {
    #[cfg(unix)]
    use std::fs;
    #[cfg(unix)]
    use std::io::{Read, Write};
    #[cfg(unix)]
    use std::net::Shutdown;
    #[cfg(unix)]
    use std::os::unix::fs::{symlink, PermissionsExt};
    #[cfg(unix)]
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;
    use std::time::Duration;

    use desktop_mcp::transport::{BoundedInput, Client, Listener, Request, MAX_INPUT};
    use serde_json::{json, Value};
    use tokio::io::AsyncReadExt;
    use tokio::sync::RwLock;
    use tokio::time::{sleep, timeout};
    use uuid::Uuid;

    const WAIT: Duration = Duration::from_secs(5);

    /// Written while a helper process starts, which holds copies of the sockets and locks of this
    /// process until its own program runs. A test that needs one gone as soon as it closes it
    /// reads this meanwhile.
    static STARTING: RwLock<()> = RwLock::const_new(());

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            Self(PathBuf::from(format!(
                "/tmp/cadara-test-{}",
                Uuid::new_v4()
            )))
        }

        #[cfg(unix)]
        fn socket(&self) -> PathBuf {
            self.0.join("window.sock")
        }

        fn listen(&self) -> Listener {
            Listener::start_in(&self.0).unwrap()
        }

        async fn connect(&self, listener: &mut Listener) -> Client {
            let client = Client::connect_in(&self.0);
            tokio::pin!(client);
            timeout(WAIT, async {
                loop {
                    tokio::select! {
                        result = &mut client => return result.unwrap(),
                        () = sleep(Duration::from_millis(1)) => assert!(listener.poll().is_empty()),
                    }
                }
            })
            .await
            .unwrap()
        }

        #[cfg(unix)]
        fn raw(&self, listener: &mut Listener) -> UnixStream {
            let mut socket = UnixStream::connect(self.socket()).unwrap();
            socket.set_read_timeout(Some(WAIT)).unwrap();
            socket.write_all(b"CADARA/1\n").unwrap();
            assert!(listener.poll().is_empty());
            socket.read_exact(&mut [0; 10]).unwrap();
            socket
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            #[cfg(unix)]
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    async fn receive(listener: &mut Listener) -> Request {
        timeout(WAIT, async {
            loop {
                let mut requests = listener.poll();
                if let Some(request) = requests.pop() {
                    assert!(requests.is_empty());
                    return request;
                }
                sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .unwrap()
    }

    fn call(client: &Client, value: Value) -> tokio::task::JoinHandle<std::io::Result<Value>> {
        let client = client.clone();
        tokio::spawn(async move { client.request(value).await })
    }

    #[tokio::test]
    async fn each_label_matches_one_live_socket_even_for_identical_calls() {
        let scratch = Scratch::new();
        let mut listener = scratch.listen();
        let a = scratch.connect(&mut listener).await;
        let b = scratch.connect(&mut listener).await;
        assert_ne!(a.label(), b.label());
        let channels = listener.channels();
        assert_eq!(channels.len(), 2);
        let value = json!({"client":"same", "id":channels[1].id, "label":b.label()});
        let first = call(&a, value.clone());
        let request = receive(&mut listener).await;
        assert_eq!(request.channel, channels[0]);
        assert_eq!(request.channel.label, a.label());
        assert_eq!(request.value, value);
        let second = call(&b, value);
        assert_eq!(receive(&mut listener).await.channel, channels[1]);
        listener.stop(channels[0].id);
        assert!(!listener.respond(channels[0].id, json!({"secret":1})));
        assert!(timeout(WAIT, first).await.unwrap().unwrap().is_err());
        assert!(listener.is_live(channels[1].id));
        assert!(listener.respond(channels[1].id, json!({"answer":2})));
        assert!(!listener.respond(channels[1].id, json!({"answer":3})));
        assert_eq!(
            timeout(WAIT, second).await.unwrap().unwrap().unwrap(),
            json!({"answer":2})
        );
        drop(listener);
        timeout(WAIT, b.closed()).await.unwrap();
        #[cfg(unix)]
        assert!(!scratch.socket().exists());
    }

    #[tokio::test]
    async fn eof_while_busy_revokes_the_call_and_queued_work_before_another_poll() {
        let scratch = Scratch::new();
        let mut listener = scratch.listen();
        let client = scratch.connect(&mut listener).await;
        let first = call(&client, json!({"operation":"edit"}));
        let id = receive(&mut listener).await.channel.id;
        let second = call(&client, json!({"operation":"read"}));
        tokio::task::yield_now().await;
        let mut stdin = BoundedInput::for_client(tokio::io::empty(), client.clone());
        assert_eq!(stdin.read(&mut [0]).await.unwrap(), 0);
        #[cfg(windows)]
        timeout(WAIT, client.closed()).await.unwrap();
        assert!(!listener.is_live(id));
        assert!(!listener.respond(id, json!({"secret":1})));
        timeout(WAIT, client.closed()).await.unwrap();
        assert!(first.await.unwrap().is_err());
        assert!(second.await.unwrap().is_err());
        assert!(listener.poll().is_empty());
        let next = scratch.connect(&mut listener).await;
        assert_ne!(listener.channels()[0].id, id);
        assert_ne!(next.label(), client.label());
        assert!(!listener.respond(id, json!({"secret":2})));
    }

    #[tokio::test]
    async fn cancellation_does_not_forward_a_stale_response_to_the_next_caller() {
        let _none_starts = STARTING.read().await;
        let scratch = Scratch::new();
        let mut listener = scratch.listen();
        let client = scratch.connect(&mut listener).await;
        let first = call(&client, json!({}));
        let id = receive(&mut listener).await.channel.id;
        first.abort();
        timeout(WAIT, client.closed()).await.unwrap();
        assert!(!listener.is_live(id));
        assert!(!listener.respond(id, json!({"stale":true})));
        assert!(client.request(json!({})).await.is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn only_a_private_owned_directory_and_socket_are_accepted() {
        let _none_starts = STARTING.read().await;
        let scratch = Scratch::new();
        assert!(Client::connect_in(&scratch.0).await.is_err());
        assert!(!scratch.0.exists());
        let listener = scratch.listen();
        assert_eq!(
            fs::metadata(&scratch.0).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(scratch.socket()).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(Listener::start_in(&scratch.0).is_err());
        let alias = Scratch::new();
        symlink(&scratch.0, &alias.0).unwrap();
        assert!(Client::connect_in(&alias.0).await.is_err());
        drop(listener);
        assert!(Listener::start_in(&alias.0).is_err());
        fs::set_permissions(&scratch.0, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(Listener::start_in(&scratch.0).is_err());
        fs::set_permissions(&scratch.0, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(scratch.socket(), b"keep").unwrap();
        assert!(Listener::start_in(&scratch.0).is_err());
        assert_eq!(fs::read(scratch.socket()).unwrap(), b"keep");
        fs::remove_file(scratch.socket()).unwrap();
        drop(UnixListener::bind(scratch.socket()).unwrap());
        drop(scratch.listen());
        assert!(!scratch.socket().exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_disconnected_helper_cannot_look_live_at_approval_with_a_queued_request() {
        let _none_starts = STARTING.blocking_read();
        let scratch = Scratch::new();
        let mut listener = scratch.listen();
        let mut socket = scratch.raw(&mut listener);
        let id = listener.channels()[0].id;
        socket.write_all(b"{}\n").unwrap();
        drop(socket);
        assert!(!listener.is_live(id));
        assert!(listener.channels().is_empty());
        assert!(listener.poll().is_empty());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_full_reply_fits_the_window_poll_budget_with_a_reading_helper() {
        use desktop_mcp::transport::MAX_REPLY;
        let scratch = Scratch::new();
        let mut listener = scratch.listen();
        let mut socket = scratch.raw(&mut listener);
        socket.write_all(b"{}\n").unwrap();
        let id = listener.poll().pop().unwrap().channel.id;
        let overhead = b"{\"image_png\":\"\"}\n".len();
        let reply = json!({"image_png":"A".repeat(MAX_REPLY - overhead)});
        assert!(listener.respond(id, reply));

        // The window polls every 100 ms. Drain each write before the next
        // tick, without making the test wait for the ten-second timeout.
        socket.set_nonblocking(true).unwrap();
        let mut bytes = Vec::new();
        for _ in 0..100 {
            assert_eq!(
                socket.read_to_end(&mut bytes).unwrap_err().kind(),
                std::io::ErrorKind::WouldBlock
            );
            if !listener.sending(id) {
                break;
            }
            assert!(listener.poll().is_empty());
        }
        assert_eq!(bytes.len(), MAX_REPLY);
        assert!(bytes.ends_with(b"\"}\n"));
        assert!(listener.is_live(id));

        // The channel can be reused, but the next reply is one byte too large.
        socket.write_all(b"{}\n").unwrap();
        assert_eq!(listener.poll().pop().unwrap().channel.id, id);
        let oversized = json!({"image_png":"A".repeat(MAX_REPLY - overhead + 1)});
        assert!(!listener.respond(id, oversized));
        assert!(!listener.is_live(id));
    }

    #[cfg(unix)]
    #[test]
    fn partial_malformed_oversized_and_pipelined_frames_never_dispatch() {
        let scratch = Scratch::new();
        let mut listener = scratch.listen();
        for bad in [
            b"bad\n".as_slice(),
            b"[]\n",
            b"{}\n{}\n",
            b"{\n",
            b"{}",
            b"{}\n",
        ] {
            let mut socket = scratch.raw(&mut listener);
            socket.write_all(bad).unwrap();
            if bad == b"{}" || bad == b"{}\n" {
                socket.shutdown(Shutdown::Write).unwrap();
            }
            assert!(listener.poll().is_empty());
            assert!(listener.channels().is_empty());
        }
        let mut socket = scratch.raw(&mut listener);
        for _ in 0..MAX_INPUT / 4096 {
            socket.write_all(&[b' '; 4096]).unwrap();
            assert!(listener.poll().is_empty());
        }
        assert!(listener.channels().is_empty());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_helper_rejects_malformed_and_oversized_replies_without_waiting_for_eof() {
        use tokio::io::AsyncWriteExt;
        let scratch = Scratch::new();
        drop(scratch.listen());
        let server = tokio::net::UnixListener::bind(scratch.socket()).unwrap();
        for bad in [b"oops\n".to_vec(), vec![b' '; 2 * 1024 * 1024]] {
            let client = async {
                let helper = Client::connect_in(&scratch.0).await.unwrap();
                assert!(helper.request(json!({})).await.is_err());
                helper.closed().await;
            };
            let window = async {
                let (mut stream, _) = server.accept().await.unwrap();
                let mut hello = [0; 9];
                stream.read_exact(&mut hello).await.unwrap();
                assert_eq!(&hello, b"CADARA/1\n");
                stream.write_all(b"1234-ABCD\n").await.unwrap();
                stream.read_exact(&mut [0; 3]).await.unwrap();
                stream.write_all(&bad).await.unwrap();
                assert_eq!(stream.read(&mut [0]).await.unwrap(), 0);
            };
            timeout(WAIT, async { tokio::join!(client, window) })
                .await
                .unwrap();
        }
    }

    /// What the helper sends, and what the window takes of one that keeps to no limit.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_call_of_64_kib_reaches_the_window_and_not_a_byte_more() {
        let scratch = Scratch::new();
        let mut listener = scratch.listen();
        let client = scratch.connect(&mut listener).await;
        let overhead = b"{\"text\":\"\"}\n".len();
        let text = |length: usize| json!({"text":"x".repeat(length - overhead)});
        let long = timeout(WAIT, client.request(text(65_537))).await.unwrap();
        assert_eq!(long.unwrap_err().kind(), std::io::ErrorKind::InvalidData);
        let sent = call(&client, text(65_536));
        let request = receive(&mut listener).await;
        assert_eq!(request.value, text(65_536));
        assert!(listener.respond(request.channel.id, json!({})));
        sent.await.unwrap().unwrap();

        for (length, taken) in [(65_536, true), (65_537, false)] {
            let mut socket = scratch.raw(&mut listener);
            let id = listener.channels().last().unwrap().id;
            let line = format!("{{}}{}\n", " ".repeat(length - 3));
            let mut requests = Vec::new();
            for part in line.as_bytes().chunks(4096) {
                // The window may have closed the socket by the last byte.
                let sent = socket.write_all(part);
                assert!(sent.is_ok() || !taken);
                requests.extend(listener.poll());
            }
            assert_eq!(requests.len(), usize::from(taken), "{length}");
            assert_eq!(listener.is_live(id), taken, "{length}");
        }
    }

    /// The window sends no longer one, so the helper takes no longer one either.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_helper_takes_a_reply_of_2_mib_and_not_a_byte_more() {
        use tokio::io::AsyncWriteExt;
        let scratch = Scratch::new();
        drop(scratch.listen());
        let server = tokio::net::UnixListener::bind(scratch.socket()).unwrap();
        for (length, taken) in [(2_097_152, true), (2_097_153, false)] {
            let client = async {
                let helper = Client::connect_in(&scratch.0).await.unwrap();
                let reply = helper.request(json!({})).await;
                assert_eq!(reply.is_ok(), taken, "{length}");
            };
            let window = async {
                let (mut stream, _) = server.accept().await.unwrap();
                stream.read_exact(&mut [0; 9]).await.unwrap();
                stream.write_all(b"1234-ABCD\n").await.unwrap();
                stream.read_exact(&mut [0; 3]).await.unwrap();
                let reply = format!("{{}}{}\n", " ".repeat(length - 3));
                // The helper closes the socket before the last byte of one too long.
                let sent = stream.write_all(reply.as_bytes()).await;
                assert!(sent.is_ok() || !taken);
            };
            timeout(WAIT, async { tokio::join!(client, window) })
                .await
                .unwrap();
        }
    }

    #[tokio::test]
    async fn a_second_window_cannot_replace_the_first_or_take_over_its_channels() {
        let _none_starts = STARTING.read().await;
        let scratch = Scratch::new();
        let mut listener = scratch.listen();
        assert!(Listener::start_in(&scratch.0).is_err());
        let client = scratch.connect(&mut listener).await;
        assert!(Listener::start_in(&scratch.0).is_err());
        let id = listener.channels()[0].id;
        assert!(client
            .request(json!({"text":"x".repeat(MAX_INPUT)}))
            .await
            .is_err());
        let read = call(&client, json!({}));
        assert_eq!(receive(&mut listener).await.channel.id, id);
        assert!(listener.respond(id, json!({"large":"x".repeat(1024 * 1024)})));
        listener.stop(id);
        timeout(WAIT, client.closed()).await.unwrap();
        assert!(read.await.unwrap().is_err());
        drop(listener);
        let mut reopened = scratch.listen();
        assert!(!reopened.is_live(id));
        assert!(reopened.poll().is_empty());
    }

    #[cfg(debug_assertions)]
    mod process {
        use super::{Scratch, STARTING, WAIT};
        use desktop_mcp::transport::{Listener, MAX_INPUT};
        use serde_json::json;
        use std::io::Write;
        use std::process::{Child, Command, Stdio};
        use std::thread::sleep;
        use std::time::{Duration, Instant};
        use uuid::Uuid;

        struct Helper(Child);

        impl Helper {
            fn start(scratch: &Scratch) -> Self {
                let _starting = STARTING.blocking_write();
                Self(
                    Command::new(env!("CARGO_BIN_EXE_hinagata-mcp"))
                        .env("CADARA_MCP_DIR", &scratch.0)
                        .env("CADARA_PROJECTS_DIR", scratch.0.join("unused"))
                        .stdin(Stdio::piped())
                        .stdout(Stdio::piped())
                        .stderr(Stdio::piped())
                        .spawn()
                        .unwrap(),
                )
            }

            fn write(&mut self, bytes: &[u8]) {
                self.0.stdin.as_mut().unwrap().write_all(bytes).unwrap();
            }

            fn wait(&mut self) {
                let until = Instant::now() + WAIT;
                loop {
                    if let Some(status) = self.0.try_wait().unwrap() {
                        assert!(status.success(), "{status}");
                        break;
                    }
                    assert!(Instant::now() < until, "helper did not exit");
                    sleep(Duration::from_millis(5));
                }
                let stderr = self.0.stderr.take().unwrap();
                assert!(std::io::read_to_string(stderr).unwrap().is_empty());
            }

            fn waiting_call(&mut self, listener: &mut Listener, name: &str) -> Uuid {
                for msg in [
                    json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
                        "protocolVersion":"2025-11-25","capabilities":{},
                        "clientInfo":{"name":"Example","version":"1"}
                    }}),
                    json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
                    json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":name}}),
                ] {
                    self.write(format!("{msg}\n").as_bytes());
                }
                let until = Instant::now() + WAIT;
                loop {
                    if let Some(call) = listener.poll().pop() {
                        assert_eq!(call.value["name"], name);
                        return call.channel.id;
                    }
                    assert!(Instant::now() < until, "helper did not call status");
                    sleep(Duration::from_millis(5));
                }
            }
        }

        impl Drop for Helper {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }

        #[test]
        fn absent_window_never_creates_a_library_or_an_endpoint() {
            let scratch = Scratch::new();
            let mut helper = Helper::start(&scratch);
            let until = Instant::now() + WAIT;
            loop {
                if let Some(status) = helper.0.try_wait().unwrap() {
                    assert!(!status.success());
                    break;
                }
                assert!(Instant::now() < until, "helper waited for a window");
                sleep(Duration::from_millis(5));
            }
            assert!(!scratch.0.exists());
            let diagnostic = std::io::read_to_string(helper.0.stderr.take().unwrap()).unwrap();
            assert!(!diagnostic.contains(scratch.0.to_str().unwrap()));
            assert!(std::io::read_to_string(helper.0.stdout.take().unwrap())
                .unwrap()
                .is_empty());
        }

        #[test]
        fn the_image_is_returned_once_as_an_image_and_never_as_text() {
            use std::io::{BufRead, BufReader};
            let scratch = Scratch::new();
            let mut listener = scratch.listen();
            let mut helper = Helper::start(&scratch);
            let id = helper.waiting_call(&mut listener, "inspect");
            let data = "iVBORw0KGgo=";
            assert!(listener.respond(
                id,
                json!({"result":{
                    "revision":"r1", "result":{"image_png":data, "width":1}
                }})
            ));
            let stdout = helper.0.stdout.take().unwrap();
            let (send, receive) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let line = BufReader::new(stdout).lines().nth(1).unwrap().unwrap();
                send.send(line).unwrap();
            });
            let line = receive.recv_timeout(WAIT).unwrap();
            let reply: serde_json::Value = serde_json::from_str(&line).unwrap();
            assert_eq!(line.matches(data).count(), 1);
            let result = &reply["result"];
            assert_eq!(
                result["structuredContent"],
                json!({"revision":"r1", "result":{"width":1}})
            );
            assert_eq!(result["content"][0]["type"], "text");
            assert_eq!(result["content"][1]["type"], "image");
            assert_eq!(result["content"][1]["mimeType"], "image/png");
            assert_eq!(result["content"][1]["data"], data);
            listener.stop(id);
            helper.wait();
        }

        #[test]
        fn window_stop_exits_the_helper_even_with_stdin_open() {
            let scratch = Scratch::new();
            let mut listener = scratch.listen();
            let mut helper = Helper::start(&scratch);
            let id = helper.waiting_call(&mut listener, "status");
            listener.stop(id);
            helper.wait();
            assert!(!listener.respond(id, json!({"private":1})));
        }

        #[test]
        fn window_stop_exits_the_helper_when_the_client_is_not_reading_stdout() {
            let scratch = Scratch::new();
            let mut listener = scratch.listen();
            let mut helper = Helper::start(&scratch);
            let id = helper.waiting_call(&mut listener, "status");
            assert!(listener.respond(id, json!({"result":{"data":"x".repeat(1024 * 1024)}})));
            helper.write(b"{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"status\"}}\n");
            let until = Instant::now() + WAIT;
            while listener.poll().is_empty() {
                assert!(
                    Instant::now() < until,
                    "the large reply did not reach the helper"
                );
                sleep(Duration::from_millis(1));
            }
            listener.stop(id);
            helper.wait();
        }

        #[test]
        fn eof_cancel_bad_frames_and_duplicate_ids_revoke_in_flight_work() {
            let scratch = Scratch::new();
            let mut listener = scratch.listen();
            for bytes in [
                Vec::new(),
                b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/cancelled\",\"params\":{\"requestId\":2}}\n".to_vec(),
                b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n".to_vec(),
                b"this is private, not json\n".to_vec(),
                format!("{{\"data\":\"{}\"}}\n", "x".repeat(MAX_INPUT)).into_bytes(),
            ] {
                let mut helper = Helper::start(&scratch);
                let id = helper.waiting_call(&mut listener, "status");
                if bytes.is_empty() {
                    drop(helper.0.stdin.take());
                } else {
                    // The helper may end before it has read all of a line it refuses.
                    let written = helper.0.stdin.as_mut().unwrap().write_all(&bytes);
                    assert!(written.is_ok() || bytes.len() > MAX_INPUT);
                }
                helper.wait();
                assert!(!listener.is_live(id));
                assert!(!listener.respond(id, json!({"private":1})));
                assert!(listener.poll().is_empty());
                assert!(listener.channels().is_empty());
            }
        }
    }
}
