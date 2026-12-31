//! Background lighting service for Chromix.
//!
//! Runs the real-time lighting engine independently of the GUI, probes real
//! hardware through the reviewed `DriverRegistry`, and optionally exposes a
//! local Windows Named Pipe (`\\.\pipe\chromix-rgb-v1`) so the GUI
//! or CLI clients can inspect state and change effects live without restarting.

use std::time::{Duration, Instant};

use clap::Parser;
use rgb_core::ipc::{MAX_IPC_LINE_BYTES, decode_request, encode_response};
use rgb_core::{
    EffectKind, EffectSpec, IpcRequest, IpcResponse, PIPE_NAME, PhaseClock, render_effect_into,
};
use rgb_drivers::DriverRegistry;
use rgb_hal::{SystemProfile, adaptive_demo_devices, conflict, discovery};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

#[derive(Parser, Debug)]
#[command(
    name = "chromix-service",
    version,
    about = "Chromix - background real-time RGB lighting service"
)]
struct Args {
    /// Run one hardware/conflict/driver scan and exit.
    #[arg(long)]
    scan_only: bool,

    /// Expose the local Windows Named Pipe IPC server for live control.
    #[arg(long)]
    daemon: bool,

    /// Seconds to run the real-time engine loop (0 = until Ctrl+C or Shutdown).
    #[arg(long, default_value_t = 0)]
    seconds: u64,

    /// Effect to render: solid, gradient, breathing, rainbow, wave, comet, spectrum, custom.
    #[arg(long, default_value = "rainbow")]
    effect: String,

    /// Engine frame rate in frames per second (1-120).
    #[arg(long, default_value_t = 60)]
    fps: u32,

    /// Print a status line every N seconds.
    #[arg(long, default_value_t = 2)]
    status_every: u64,
}

struct IpcEnvelope {
    request: IpcRequest,
    reply: oneshot::Sender<IpcResponse>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let args = Args::parse();
    let sys_profile = SystemProfile::detect();
    let conflicts = conflict::detect_conflicts();
    let hardware = discovery::scan_hardware();
    let registry = DriverRegistry::default();

    println!("=== Chromix service scan ({}) ===", sys_profile.summary_label());
    println!("Registered protocol drivers ({}):", registry.driver_names().len());
    for drv in registry.driver_names() {
        println!("  + {drv}");
    }

    println!("Hardware entries on the bus: {}", hardware.len());
    for hw in hardware.iter().take(12) {
        let vendor_flag = if hw.is_vendor_hid() { " [VENDOR HID]" } else { "" };
        println!(
            "  [{:<3}] {}  ({}) · {}{}",
            hw.transport.label(),
            rgb_drivers::describe_hardware(hw),
            hw.vid_pid(),
            hw.descriptor_summary(),
            vendor_flag
        );
    }
    if hardware.len() > 12 {
        println!("  ... and {} more", hardware.len() - 12);
    }

    if conflicts.is_empty() {
        println!("Conflict check: no known RGB control software is running.");
    } else {
        println!(
            "Conflict check: {} known RGB control program(s) running:",
            conflicts.len()
        );
        for c in &conflicts {
            println!("  ! {} ({})", c.product, c.exe_name);
        }
    }

    // Trusted plugin manifest locations only (never untrusted CWD).
    let mut plugins = Vec::new();
    if let Some(dirs) = directories::ProjectDirs::from("io", "Chromix", "Chromix") {
        plugins.extend(rgb_plugins::load_dir(&dirs.config_dir().join("plugins")));
    }
    if let Some(exe_plugins) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|dir| dir.join("plugins")))
    {
        for manifest in rgb_plugins::load_dir(&exe_plugins) {
            if !plugins.iter().any(|p| p.plugin.id == manifest.plugin.id) {
                plugins.push(manifest);
            }
        }
    }
    println!("Plugins loaded: {}", plugins.len());

    if args.scan_only {
        return Ok(());
    }

    let kind = EffectKind::from_key(&args.effect).ok_or_else(|| {
        anyhow::anyhow!(
            "unknown effect '{}' (use solid, gradient, breathing, rainbow, wave, comet, spectrum, or custom)",
            args.effect
        )
    })?;
    let mut effect = EffectSpec {
        kind,
        ..EffectSpec::default()
    }
    .normalized();

    let real_devices = registry.probe_writable_devices(&hardware);
    let mut devices = if !real_devices.is_empty() {
        real_devices
    } else {
        adaptive_demo_devices(sys_profile.machine_kind)
    };

    let mut fps = args.fps.clamp(1, 120);
    println!("\n=== Real-time engine ({}, {} FPS) ===", effect.kind.label(), fps);
    for dev in &devices {
        let info = dev.info();
        println!(
            "  controlled: {} ({} LEDs, {})",
            info.name,
            info.led_count,
            info.transport.label()
        );
    }

    let token = CancellationToken::new();
    let signal_token = token.clone();
    tokio::spawn(async move {
        let _ = tokio::signal::ctrl_c().await;
        signal_token.cancel();
    });

    let (ipc_tx, mut ipc_rx) = mpsc::channel::<IpcEnvelope>(32);
    if args.daemon {
        spawn_ipc_server(ipc_tx, token.clone());
    }

    let started = Instant::now();
    let deadline = (args.seconds > 0).then(|| started + Duration::from_secs(args.seconds));

    let mut ticker = make_ticker(fps);
    let mut frames_in_window: u32 = 0;
    let mut window_start = Instant::now();
    let mut last_tick = Instant::now();
    let mut clock = PhaseClock::new();
    let mut frame_buf = Vec::new();
    let mut preview_buf = Vec::with_capacity(1);

    loop {
        tokio::select! {
            _ = token.cancelled() => {
                println!("Service shutting down.");
                break;
            }
            Some(env) = ipc_rx.recv() => {
                let response = match env.request {
                    IpcRequest::Ping => IpcResponse::Pong {
                        version: env!("CARGO_PKG_VERSION").to_string(),
                        fps,
                        device_count: devices.len(),
                    },
                    IpcRequest::GetState => IpcResponse::State {
                        effect: effect.clone(),
                        fps,
                        device_count: devices.len(),
                    },
                    IpcRequest::SetEffect { effect: next } => {
                        effect = next.normalized();
                        IpcResponse::Ok
                    }
                    IpcRequest::SetFps { fps: next_fps } => {
                        fps = next_fps.clamp(1, 120);
                        ticker = make_ticker(fps);
                        IpcResponse::Ok
                    }
                    IpcRequest::Shutdown => {
                        token.cancel();
                        IpcResponse::Ok
                    }
                };
                let _ = env.reply.send(response);
            }
            _ = ticker.tick() => {
                let now = Instant::now();
                let dt = now.duration_since(last_tick).as_secs_f64();
                last_tick = now;
                let phase = clock.advance(dt, effect.speed);

                for dev in devices.iter_mut() {
                    let led_count = dev.info().led_count;
                    render_effect_into(&effect, led_count, phase, 0.0, &mut frame_buf);
                    if let Err(err) = dev.write_frame(&frame_buf) {
                        eprintln!("Frame rejected by {}: {err}", dev.info().name);
                    }
                }

                frames_in_window += 1;
                let window = window_start.elapsed();
                if window >= Duration::from_secs(args.status_every.max(1)) {
                    let measured_fps = frames_in_window as f32 / window.as_secs_f32();
                    let elapsed_s = started.elapsed().as_secs_f64();
                    render_effect_into(&effect, 1, phase, 0.0, &mut preview_buf);
                    println!(
                        "t={:5.1}s  fps={measured_fps:5.1}  effect={:<11}  first_led={}  frames={}",
                        elapsed_s,
                        effect.kind.label(),
                        preview_buf.first().copied().unwrap_or_default().to_hex(),
                        frames_in_window
                    );
                    frames_in_window = 0;
                    window_start = Instant::now();
                }

                if let Some(deadline) = deadline {
                    if Instant::now() >= deadline {
                        println!("Finished {} second(s) of real-time rendering.", args.seconds);
                        break;
                    }
                }
            }
        }
    }

    Ok(())
}

fn make_ticker(fps: u32) -> tokio::time::Interval {
    let mut ticker = tokio::time::interval(Duration::from_secs_f64(1.0 / fps.clamp(1, 120) as f64));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    ticker
}

#[cfg(windows)]
fn spawn_ipc_server(tx: mpsc::Sender<IpcEnvelope>, token: CancellationToken) {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::windows::named_pipe::ServerOptions;

    println!("IPC daemon listening on {PIPE_NAME}");

    tokio::spawn(async move {
        let mut first_instance = true;
        loop {
            let server = match ServerOptions::new()
                .first_pipe_instance(first_instance)
                .create(PIPE_NAME)
            {
                Ok(s) => {
                    first_instance = false;
                    s
                }
                Err(err) => {
                    tracing::error!("Could not create Named Pipe {PIPE_NAME}: {err}");
                    break;
                }
            };

            let connected = tokio::select! {
                _ = token.cancelled() => break,
                res = server.connect() => res,
            };

            if let Err(err) = connected {
                tracing::warn!("IPC client connect error: {err}");
                continue;
            }

            let client_tx = tx.clone();
            let client_token = token.clone();
            tokio::spawn(async move {
                let (reader, mut writer) = tokio::io::split(server);
                let mut lines = BufReader::new(reader);
                let mut buf = String::new();

                loop {
                    buf.clear();
                    let read_res = tokio::select! {
                        _ = client_token.cancelled() => break,
                        r = lines.read_line(&mut buf) => r,
                    };
                    match read_res {
                        Ok(0) => break, // EOF
                        Ok(n) if n > MAX_IPC_LINE_BYTES => {
                            let resp = IpcResponse::Error {
                                message: "message too large".into(),
                            };
                            if let Ok(line) = encode_response(&resp) {
                                let _ = writer.write_all(line.as_bytes()).await;
                            }
                            break;
                        }
                        Ok(_) => {
                            let resp = match decode_request(&buf) {
                                Ok(req) => {
                                    let (reply_tx, reply_rx) = oneshot::channel();
                                    if client_tx
                                        .send(IpcEnvelope {
                                            request: req,
                                            reply: reply_tx,
                                        })
                                        .await
                                        .is_ok()
                                    {
                                        reply_rx.await.unwrap_or(IpcResponse::Error {
                                            message: "engine unavailable".into(),
                                        })
                                    } else {
                                        IpcResponse::Error {
                                            message: "service stopped".into(),
                                        }
                                    }
                                }
                                Err(msg) => IpcResponse::Error { message: msg },
                            };
                            if let Ok(line) = encode_response(&resp) {
                                if writer.write_all(line.as_bytes()).await.is_err() {
                                    break;
                                }
                            }
                        }
                        Err(_) => break,
                    }
                }
            });
        }
    });
}

#[cfg(not(windows))]
fn spawn_ipc_server(_tx: mpsc::Sender<IpcEnvelope>, _token: CancellationToken) {
    tracing::warn!("Named Pipe IPC daemon is currently implemented for Windows only.");
}
