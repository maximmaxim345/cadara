//! Pause the native answer while the window continues to handle other requests.

use super::{chooser::Chooser, Dispatch, Window};
use iced::futures::{channel::oneshot, stream::BoxStream, FutureExt, StreamExt};
use iced_runtime::{task::into_stream, Action};
use serde_json::json;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use uuid::Uuid;

struct Panel {
    answer: oneshot::Sender<Option<rfd::FileHandle>>,
    task: BoxStream<'static, Action<()>>,
}

impl Panel {
    fn hold(chooser: &mut Chooser, w: &Window, channel: Uuid, handle: Uuid) -> Self {
        let (answer, waiting) = oneshot::channel();
        let task = chooser.choose(&w.auth, channel, handle, |extension| {
            assert_eq!(extension, "step");
            waiting.map(Result::unwrap)
        });
        let mut task = into_stream(task).unwrap();
        assert!(task.next().now_or_never().is_none());
        assert!(chooser.poll(&w.auth).is_none());
        assert!(chooser.is_open());
        Self { answer, task }
    }

    // A revoked task sends nothing, even when the OS finishes the panel later.
    fn finish(mut self, path: Option<PathBuf>) -> bool {
        let _ = self.answer.send(path.map(Into::into));
        match self.task.next().now_or_never().unwrap() {
            Some(Action::Output(())) => true,
            None => false,
            _ => panic!("a chooser only wakes the window"),
        }
    }
}

fn pending(w: &mut Window, channel: Uuid, handle: Uuid) {
    let Dispatch::Retry(reply) = w
        .begin(channel, "export_file", json!({"handle":handle}))
        .unwrap()
    else {
        panic!("no approval was given")
    };
    assert_eq!(reply["result"]["state"], "pending");
    assert_eq!(reply["result"]["handle"], json!(handle));
    assert!(!reply.to_string().contains("private"));
}

#[test]
fn another_connection_can_deliver_its_file_while_a_picker_waits() {
    let mut w = Window::new();
    let a = w.connect();
    let b = w.connect();
    let first = w.request(a, w.part, "step");
    let other = w.request(b, w.part, "step");
    let path_b = w.dir.join("private-b.step");
    w.auth.approve_export(b, other, &path_b).unwrap();
    let mut chooser = Chooser::default();
    let panel = Panel::hold(&mut chooser, &w, a, first);
    pending(&mut w, a, first);
    let done = w.run(b, "export_file", json!({"handle":other}));
    let reply = w.finish(b, done).unwrap();
    assert_eq!(reply["result"]["state"], "exported");
    assert!(!reply.to_string().contains("private"));
    assert!(path_b.is_file());
    let second = w.request(b, w.part, "step");
    for (id, handle) in [(a, first), (b, second)] {
        let duplicate = chooser.choose(&w.auth, id, handle, |_| std::future::ready(None));
        assert!(into_stream(duplicate).is_none());
    }
    let path_a = w.dir.join("private-a.step");
    assert!(panel.finish(Some(path_a.clone())));
    let (id, handle, path) = chooser.poll(&w.auth).unwrap();
    assert_eq!((id, handle, &path), (a, first, &path_a));
    w.auth.approve_export(id, handle, &path).unwrap();
    assert!(chooser.poll(&w.auth).is_none());
    assert!(!chooser.is_open());
    pending(&mut w, b, second);
    let done = w.run(a, "export_file", json!({"handle":first}));
    let reply = w.finish(a, done).unwrap();
    assert_eq!(reply["result"]["state"], "exported");
    assert!(!reply.to_string().contains("private"));
    assert!(path_a.is_file());
    assert!(w.begin(a, "export_file", json!({"handle":first})).is_err());
}

#[test]
fn a_queued_answer_does_not_follow_a_replaced_connection_request_or_revision() {
    for case in ["withdraw", "stop", "close", "expire", "edit"] {
        let mut w = Window::new();
        let channel = w.connect();
        let handle = w.request(channel, w.part, "step");
        let mut chooser = Chooser::default();
        let panel = Panel::hold(&mut chooser, &w, channel, handle);
        assert!(panel.finish(Some(w.dir.join("private.step"))));
        match case {
            "withdraw" => w.auth.dismiss_export(channel, handle),
            "stop" => {
                w.auth.stop(channel);
                // Even reusing an internal channel ID must not reuse consent.
                w.approve(channel);
            }
            "close" => {
                w.auth.clear();
                w.approve(channel);
            }
            "expire" => w.auth.retain(|_, grant| {
                grant
                    .unwrap()
                    .expire_export(Instant::now() + Duration::from_secs(301));
                true
            }),
            "edit" => {
                w.two_boxes();
                w.auth.check(channel, &w.project, &w.cache, &w.reg).unwrap();
            }
            _ => unreachable!(),
        }
        let next = w.request(channel, w.part, "step");
        assert_ne!(next, handle);
        assert!(chooser.poll(&w.auth).is_none(), "{case}");
        assert!(!chooser.is_open());
        pending(&mut w, channel, next);
        assert_eq!(std::fs::read_dir(&w.dir).unwrap().count(), 0);
    }
}

#[test]
fn a_late_callback_cannot_finish_a_new_picker_and_cancel_leaves_the_request_pending() {
    let mut w = Window::new();
    let channel = w.connect();
    let handle = w.request(channel, w.part, "step");
    let mut chooser = Chooser::default();
    let old = Panel::hold(&mut chooser, &w, channel, handle);
    w.auth.dismiss_export(channel, handle);
    chooser.prune(&w.auth);
    let next = w.request(channel, w.part, "step");
    let current = Panel::hold(&mut chooser, &w, channel, next);
    assert!(!old.finish(Some(w.dir.join("private-old.step"))));
    assert!(chooser.poll(&w.auth).is_none());
    assert!(chooser.is_open());
    assert!(current.finish(None));
    assert!(chooser.poll(&w.auth).is_none());
    assert!(!chooser.is_open());
    pending(&mut w, channel, next);
    let again = Panel::hold(&mut chooser, &w, channel, next);
    let path = w.dir.join("private-new.step");
    assert!(again.finish(Some(path.clone())));
    assert_eq!(chooser.poll(&w.auth), Some((channel, next, path)));
}

#[test]
fn closing_the_box_discards_the_old_picker_even_for_the_same_request() {
    let mut w = Window::new();
    let id = w.connect();
    let handle = w.request(id, w.part, "step");
    let mut chooser = Chooser::default();
    let old = Panel::hold(&mut chooser, &w, id, handle);
    chooser.cancel();
    let current = Panel::hold(&mut chooser, &w, id, handle);
    assert!(!old.finish(Some(w.dir.join("private-old.step"))));
    assert!(chooser.poll(&w.auth).is_none());
    pending(&mut w, id, handle);
    let path = w.dir.join("private-new.step");
    assert!(current.finish(Some(path.clone())));
    assert_eq!(chooser.poll(&w.auth), Some((id, handle, path)));
}

// Keep the rendered pixels, but force several writes even for a simple box.
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
fn uncompressed_png(encoded: &str) -> String {
    use data_encoding::BASE64;
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    use image::{ExtendedColorType, ImageEncoder};

    let png = BASE64.decode(encoded.as_bytes()).unwrap();
    let pixels = image::load_from_memory(&png).unwrap().to_rgba8();
    let mut large = Vec::new();
    PngEncoder::new_with_quality(
        &mut large,
        CompressionType::Uncompressed,
        FilterType::NoFilter,
    )
    .write_image(
        &pixels,
        pixels.width(),
        pixels.height(),
        ExtendedColorType::Rgba8,
    )
    .unwrap();
    BASE64.encode(&large)
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
#[tokio::test]
async fn a_new_connection_receives_a_render_over_several_polls_while_the_picker_waits() {
    use desktop_mcp::transport::{Client, Listener};
    use tokio::time::{sleep, timeout};

    async fn drive<F: std::future::Future>(client: F, mut tick: impl FnMut()) -> F::Output {
        tokio::pin!(client);
        timeout(Duration::from_secs(5), async {
            loop {
                tokio::select! {
                    reply = &mut client => return reply,
                    () = sleep(Duration::from_millis(1)) => tick(),
                }
            }
        })
        .await
        .unwrap()
    }

    let ipc = PathBuf::from(format!("/tmp/cadara-picker-{}", Uuid::new_v4()));
    let mut listener = Listener::start_in(&ipc).unwrap();
    let mut w = Window::new();
    let first = drive(Client::connect_in(&ipc), || {
        assert!(listener.poll().is_empty());
    })
    .await
    .unwrap();
    let id = listener.channels()[0].id;
    w.approve(id);
    let handle = w.request(id, w.part, "step");
    let mut chooser = Chooser::default();
    let panel = Panel::hold(&mut chooser, &w, id, handle);

    let second = drive(Client::connect_in(&ipc), || {
        assert!(listener.poll().is_empty());
        assert!(chooser.poll(&w.auth).is_none());
        assert!(chooser.is_open());
    })
    .await
    .unwrap();
    assert_ne!(first.label(), second.label());
    let channel = listener
        .channels()
        .into_iter()
        .find(|c| c.label == second.label())
        .unwrap();
    let other = channel.id;
    w.auth.connect(other, channel.label);
    assert_eq!(w.auth.status(other).unwrap()["approved"], false);
    w.approve(other);
    let grant = w.auth.get(other).unwrap().id;
    assert_ne!(w.auth.get(id).unwrap().id, grant);
    let args = json!({"grant":grant,"document":w.part,"width_px":512,"height_px":512});
    let call = second.request(json!({"name":"render","arguments":args}));
    let mut resumed = 0;
    let mut expected = String::new();
    let reply = drive(call, || {
        w.auth.guard_replies(&mut listener, |auth, channel| {
            assert_eq!(channel, other);
            resumed += 1;
            auth.check(channel, &w.project, &w.cache, &w.reg)
        });
        for mut request in listener.poll() {
            assert_eq!(request.channel.id, other);
            assert_eq!(request.value["name"], "render");
            assert_eq!(request.value["arguments"], args);
            let done = w.run(other, "render", request.value["arguments"].take());
            let mut answer = w.finish(other, done).unwrap();
            let field = &mut answer["result"]["image_png"];
            expected = uncompressed_png(field.as_str().unwrap());
            *field = json!(expected);
            w.auth
                .respond(&mut listener, other, json!({"result":answer}));
            assert!(listener.sending(other));
        }
        assert!(chooser.poll(&w.auth).is_none());
        assert!(chooser.is_open());
        assert!(listener.is_live(id));
    })
    .await
    .unwrap();
    assert!(resumed >= 2, "reply resumed on {resumed} polls");
    assert_eq!(reply["result"]["grant"], json!(grant));
    assert!(reply["result"]["result"]["image_png"] == expected);
    pending(&mut w, id, handle);
    let path = w.dir.join("private-first.step");
    assert!(panel.finish(Some(path.clone())));
    assert_eq!(chooser.poll(&w.auth), Some((id, handle, path)));
    drop(listener);
    #[cfg(unix)]
    std::fs::remove_dir(ipc).unwrap();
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn a_split_request_finishes_while_another_connections_picker_waits_and_disconnects() {
    use desktop_mcp::transport::Listener;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::unix::net::UnixStream;

    let ipc = PathBuf::from(format!("/tmp/cadara-picker-{}", Uuid::new_v4()));
    let mut listener = Listener::start_in(&ipc).unwrap();
    let connect = |listener: &mut Listener| {
        let mut socket = UnixStream::connect(ipc.join("window.sock")).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        socket.write_all(b"CADARA/1\n").unwrap();
        assert!(listener.poll().is_empty());
        socket.read_exact(&mut [0; 10]).unwrap();
        socket
    };
    let mut w = Window::new();
    let first = connect(&mut listener);
    let id = listener.channels()[0].id;
    w.approve(id);
    let handle = w.request(id, w.part, "step");
    let mut second = connect(&mut listener);
    second.write_all(b"{\"name\":").unwrap();
    assert!(listener.poll().is_empty());

    let mut chooser = Chooser::default();
    let panel = Panel::hold(&mut chooser, &w, id, handle);
    second.write_all(b"\"status\",\"arguments\":{}}\n").unwrap();
    let request = listener.poll().pop().unwrap();
    assert_eq!(request.value["name"], "status");
    let other = request.channel.id;
    assert_ne!(other, id);
    w.approve(other);
    let status = w.auth.status(other).unwrap();
    w.auth
        .respond(&mut listener, other, json!({"result":status}));
    let mut reply = String::new();
    BufReader::new(&second).read_line(&mut reply).unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&reply).unwrap()["result"],
        status
    );
    assert!(chooser.poll(&w.auth).is_none());

    drop(first);
    assert!(listener.poll().is_empty());
    w.auth.retain(|channel, _| listener.is_live(channel));
    assert!(w.auth.get(id).is_none());
    let next = w.request(other, w.part, "step");
    assert!(panel.finish(Some(w.dir.join("private-late.step"))));
    assert!(chooser.poll(&w.auth).is_none());
    pending(&mut w, other, next);
    drop(listener);
    std::fs::remove_dir(ipc).unwrap();
}
