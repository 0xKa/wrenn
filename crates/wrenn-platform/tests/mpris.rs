#![forbid(unsafe_code)]
#![cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
))]

use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use wrenn_platform::{Config, ControlEvent, MediaControls, Metadata, Playback};
use zbus::blocking::{Connection, Proxy, fdo::DBusProxy};
use zbus::names::BusName;

const BUS_NAME: &str = "org.mpris.MediaPlayer2.wrenn";
const OBJECT_PATH: &str = "/org/mpris/MediaPlayer2";

fn require_private_bus() {
    assert_eq!(
        std::env::var("WRENN_MPRIS_PRIVATE_BUS").ok().as_deref(),
        Some("1"),
        "refusing to touch the user's real session bus; run via `scripts/mpris-test`"
    );
}

fn wait_for_bus_name(conn: &Connection, name: &str, want_owned: bool, timeout: Duration) {
    let dbus = DBusProxy::new(conn).expect("DBusProxy");
    let bus_name = BusName::try_from(name).expect("valid bus name");
    let start = Instant::now();
    loop {
        if dbus.name_has_owner(bus_name.clone()).unwrap_or(false) == want_owned {
            return;
        }
        assert!(
            start.elapsed() < timeout,
            "timed out waiting for bus name {name} owned={want_owned}"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

fn run_playerctl(args: &[&str]) -> String {
    let out = Command::new("playerctl")
        .args(args)
        .output()
        .expect("failed to execute playerctl");
    assert!(
        out.status.success(),
        "playerctl {:?} failed ({}): stdout={:?} stderr={:?}",
        args,
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn wait_for_playerctl_value(args: &[&str], expected: &str, timeout: Duration) {
    let start = Instant::now();
    loop {
        let out = Command::new("playerctl").args(args).output();
        if let Ok(out) = out
            && out.status.success()
        {
            let got = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            if got == expected {
                return;
            }
            if start.elapsed() >= timeout {
                panic!("playerctl {args:?} returned {got:?}, expected {expected:?}");
            }
        } else if start.elapsed() >= timeout {
            panic!("playerctl {args:?} never succeeded with {expected:?}");
        }
        thread::sleep(Duration::from_millis(25));
    }
}

fn recv_event(rx: &Receiver<ControlEvent>) -> ControlEvent {
    rx.recv_timeout(Duration::from_secs(3))
        .expect("timed out waiting for MPRIS ControlEvent")
}

#[test]
#[ignore = "requires an isolated D-Bus session; run via scripts/mpris-test"]
fn mpris_publishes_metadata_playback_volume_and_receives_commands() {
    require_private_bus();

    let conn = Connection::session().expect("connect to private session bus");
    let (tx, rx) = mpsc::channel();
    let mut controls = MediaControls::new(Config::default(), move |ev| {
        let _ = tx.send(ev);
    })
    .expect("MediaControls::new on private bus");

    assert_eq!(controls.dbus_name(), "wrenn");
    wait_for_bus_name(&conn, BUS_NAME, true, Duration::from_secs(3));

    // Verify org.mpris.MediaPlayer2.Identity.
    let app_proxy = Proxy::new(&conn, BUS_NAME, OBJECT_PATH, "org.mpris.MediaPlayer2")
        .expect("org.mpris.MediaPlayer2 proxy");
    let identity: String = app_proxy.get_property("Identity").expect("Identity");
    assert_eq!(identity, "Wrenn");

    // Publish metadata, playback status/position, and volume.
    controls
        .set_metadata(Metadata {
            title: Some("Paper Boats".to_owned()),
            artist: Some("The Lanterns".to_owned()),
            album: Some("Harbor Light".to_owned()),
            cover_path: Some(PathBuf::from("/tmp/wrenn cover/art #1.jpg")),
            duration_ms: Some(214_000),
        })
        .expect("set_metadata");
    controls
        .set_playback(Playback::Playing {
            position_ms: 86_000,
        })
        .expect("set_playback Playing");
    controls.set_volume(0.65).expect("set_volume");

    // Verify published properties via playerctl and zbus.
    wait_for_playerctl_value(
        &["-p", "wrenn", "status"],
        "Playing",
        Duration::from_secs(3),
    );
    wait_for_playerctl_value(
        &["-p", "wrenn", "metadata", "xesam:title"],
        "Paper Boats",
        Duration::from_secs(3),
    );
    assert_eq!(
        run_playerctl(&["-p", "wrenn", "metadata", "xesam:artist"]),
        "The Lanterns"
    );
    assert_eq!(
        run_playerctl(&["-p", "wrenn", "metadata", "xesam:album"]),
        "Harbor Light"
    );
    assert_eq!(
        run_playerctl(&["-p", "wrenn", "metadata", "mpris:length"]),
        "214000000"
    );
    assert_eq!(
        run_playerctl(&["-p", "wrenn", "metadata", "mpris:artUrl"]),
        "file:///tmp/wrenn%20cover/art%20%231.jpg"
    );

    let player_proxy = Proxy::new(
        &conn,
        BUS_NAME,
        OBJECT_PATH,
        "org.mpris.MediaPlayer2.Player",
    )
    .expect("org.mpris.MediaPlayer2.Player proxy");
    let position_us: i64 = player_proxy.get_property("Position").expect("Position");
    assert_eq!(position_us, 86_000_000);
    let volume: f64 = player_proxy.get_property("Volume").expect("Volume");
    assert!((volume - 0.65).abs() < 1e-6, "unexpected volume: {volume}");

    // Transition playback status to Paused and verify playerctl sees it.
    controls
        .set_playback(Playback::Paused {
            position_ms: 90_000,
        })
        .expect("set_playback Paused");
    wait_for_playerctl_value(&["-p", "wrenn", "status"], "Paused", Duration::from_secs(3));

    // Send transport, seek, position, and volume commands via playerctl.
    run_playerctl(&["-p", "wrenn", "play-pause"]);
    assert_eq!(recv_event(&rx), ControlEvent::Toggle);

    run_playerctl(&["-p", "wrenn", "next"]);
    assert_eq!(recv_event(&rx), ControlEvent::Next);

    run_playerctl(&["-p", "wrenn", "previous"]);
    assert_eq!(recv_event(&rx), ControlEvent::Previous);

    run_playerctl(&["-p", "wrenn", "stop"]);
    assert_eq!(recv_event(&rx), ControlEvent::Stop);

    run_playerctl(&["-p", "wrenn", "position", "42"]);
    assert_eq!(recv_event(&rx), ControlEvent::SetPosition(42_000));

    run_playerctl(&["-p", "wrenn", "position", "10+"]);
    assert_eq!(recv_event(&rx), ControlEvent::Seek(10_000));

    run_playerctl(&["-p", "wrenn", "volume", "0.4"]);
    match recv_event(&rx) {
        ControlEvent::SetVolume(v) => assert!((v - 0.4).abs() < 1e-6, "got {v}"),
        other => panic!("expected SetVolume(0.4), got {other:?}"),
    }

    // Send Raise and Quit directly on org.mpris.MediaPlayer2.
    app_proxy.call_noreply("Raise", &()).expect("call Raise");
    assert_eq!(recv_event(&rx), ControlEvent::Raise);

    app_proxy.call_noreply("Quit", &()).expect("call Quit");
    assert_eq!(recv_event(&rx), ControlEvent::Quit);

    // Dropping MediaControls must cleanly release the bus name.
    drop(controls);
    wait_for_bus_name(&conn, BUS_NAME, false, Duration::from_secs(3));
}

#[test]
#[ignore = "requires an isolated D-Bus session; run via scripts/mpris-test"]
fn second_instance_falls_back_to_pid_bus_suffix() {
    require_private_bus();

    let conn = Connection::session().expect("connect to private session bus");
    let first = MediaControls::new(Config::default(), |_| {}).expect("first instance");
    assert_eq!(first.dbus_name(), "wrenn");
    wait_for_bus_name(&conn, BUS_NAME, true, Duration::from_secs(3));

    let second = MediaControls::new(Config::default(), |_| {}).expect("second instance");
    let expected = format!("wrenn.instance{}", std::process::id());
    assert_eq!(second.dbus_name(), expected);
    wait_for_bus_name(
        &conn,
        &format!("org.mpris.MediaPlayer2.{expected}"),
        true,
        Duration::from_secs(3),
    );

    drop(second);
    drop(first);
    wait_for_bus_name(&conn, BUS_NAME, false, Duration::from_secs(3));
}
