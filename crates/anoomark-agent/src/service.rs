// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC
// Drafted by Google Gemini 3.8 Flash (via Antigravity CLI); API fixes, failure
// actions and status helper by the maintainers. See docs/ai-provenance.md.

//! Run the agent as a Windows service.
//!
//! `anoomark-agent service install --config C:\ProgramData\AnooMark\agent.toml`
//! registers the service (automatic, delayed start, restarts on failure);
//! the Service Control Manager then starts `anoomark-agent service run`.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use anyhow::{Context, Result};
use windows_service::define_windows_service;
use windows_service::service::{
    ServiceAccess, ServiceAction, ServiceActionType, ServiceControl, ServiceControlAccept,
    ServiceErrorControl, ServiceExitCode, ServiceFailureActions, ServiceFailureResetPeriod,
    ServiceInfo, ServiceStartType, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{
    self, ServiceControlHandlerResult, ServiceStatusHandle,
};
use windows_service::service_dispatcher;
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};

/// Default service name.
pub const DEFAULT_NAME: &str = "AnooMarkAgent";

static SERVICE_CONFIG: OnceLock<(String, PathBuf)> = OnceLock::new();

define_windows_service!(ffi_service_main, service_main);

fn service_main(_arguments: Vec<OsString>) {
    if let Some((name, config)) = SERVICE_CONFIG.get() {
        if let Err(e) = run_service(name, config.clone()) {
            tracing::error!("service failed: {e:#}");
        }
    }
}

fn report(
    handle: &ServiceStatusHandle,
    state: ServiceState,
    exit_code: ServiceExitCode,
) -> Result<()> {
    let accepted = if state == ServiceState::Running {
        ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN
    } else {
        ServiceControlAccept::empty()
    };
    let pending = matches!(
        state,
        ServiceState::StartPending | ServiceState::StopPending
    );
    handle
        .set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: state,
            controls_accepted: accepted,
            exit_code,
            checkpoint: 0,
            wait_hint: if pending {
                Duration::from_secs(10)
            } else {
                Duration::ZERO
            },
            process_id: None,
        })
        .context("reporting service status")
}

fn absolute(p: &Path) -> Result<PathBuf> {
    Ok(if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir()
            .context("resolving current directory")?
            .join(p)
    })
}

fn run_service(name: &str, config_path: PathBuf) -> Result<()> {
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let shutdown_tx = Mutex::new(Some(shutdown_tx));
    let handle = service_control_handler::register(name, move |event| match event {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            if let Some(tx) = shutdown_tx.lock().ok().and_then(|mut t| t.take()) {
                let _ = tx.send(());
            }
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    })
    .context("registering service control handler")?;
    report(
        &handle,
        ServiceState::StartPending,
        ServiceExitCode::Win32(0),
    )?;

    // The SCM starts services in System32: resolve relative paths in the
    // config (spool, templates, TLS files) next to the config file, and log
    // there, since a service has no console.
    let result = (|| {
        let config_path = absolute(&config_path)?;
        let dir = config_path
            .parent()
            .context("config file has no parent directory")?
            .to_path_buf();
        std::env::set_current_dir(&dir)
            .with_context(|| format!("changing directory to {}", dir.display()))?;
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("anoomark-agent.log"))
            .context("opening anoomark-agent.log")?;
        let _ = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(Mutex::new(log))
            .with_env_filter(
                tracing_subscriber::EnvFilter::try_from_default_env()
                    .unwrap_or_else(|_| "info".into()),
            )
            .try_init();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .context("building tokio runtime")?;
        report(&handle, ServiceState::Running, ServiceExitCode::Win32(0))?;
        runtime.block_on(crate::serve(config_path, async move {
            let _ = shutdown_rx.await;
            tracing::info!("service stopping; queued jobs stay in the spool");
        }))
    })();

    let _ = report(
        &handle,
        ServiceState::StopPending,
        ServiceExitCode::Win32(0),
    );
    let exit = match &result {
        Ok(()) => ServiceExitCode::Win32(0),
        Err(e) => {
            tracing::error!("agent stopped with an error: {e:#}");
            ServiceExitCode::ServiceSpecific(1)
        }
    };
    report(&handle, ServiceState::Stopped, exit)?;
    result
}

/// Register the service: automatic (delayed) start as LocalService,
/// restarting after 5 s, 30 s and 60 s if it fails.
pub fn install(name: &str, config: &Path) -> Result<()> {
    let exe = std::env::current_exe().context("resolving the agent executable")?;
    let config = absolute(config)?;
    anyhow::ensure!(
        config.is_file(),
        "config file {} does not exist",
        config.display()
    );
    let manager = ServiceManager::local_computer(
        None::<&str>,
        ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
    )
    .context("connecting to the Service Control Manager (run as Administrator)")?;
    let info = ServiceInfo {
        name: OsString::from(name),
        display_name: OsString::from("AnooMark edge agent"),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: exe,
        launch_arguments: vec![
            OsString::from("service"),
            OsString::from("run"),
            OsString::from("--name"),
            OsString::from(name),
            OsString::from("--config"),
            config.clone().into_os_string(),
        ],
        dependencies: vec![],
        account_name: Some(OsString::from(r"NT AUTHORITY\LocalService")),
        account_password: None,
    };
    let service = manager
        .create_service(&info, ServiceAccess::CHANGE_CONFIG | ServiceAccess::START)
        .context("creating the service")?;
    service
        .set_description("Prints labels from ERP systems; queues jobs on disk so none are lost.")
        .context("setting the service description")?;
    service
        .set_delayed_auto_start(true)
        .context("setting delayed start")?;
    let restart = |secs| ServiceAction {
        action_type: ServiceActionType::Restart,
        delay: Duration::from_secs(secs),
    };
    service
        .update_failure_actions(ServiceFailureActions {
            reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(24 * 3600)),
            reboot_msg: None,
            command: None,
            actions: Some(vec![restart(5), restart(30), restart(60)]),
        })
        .context("setting restart on failure")?;
    service
        .set_failure_actions_on_non_crash_failures(true)
        .context("setting restart on error exit")?;
    println!(
        "installed service `{name}` for {}\nstart it with: sc.exe start {name}",
        config.display()
    );
    Ok(())
}

/// Stop the service if it is running, then delete it.
pub fn uninstall(name: &str) -> Result<()> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .context("connecting to the Service Control Manager (run as Administrator)")?;
    let service = manager
        .open_service(
            name,
            ServiceAccess::STOP | ServiceAccess::QUERY_STATUS | ServiceAccess::DELETE,
        )
        .with_context(|| format!("opening service `{name}`"))?;
    if service
        .query_status()
        .is_ok_and(|s| s.current_state != ServiceState::Stopped)
    {
        let _ = service.stop();
        for _ in 0..30 {
            std::thread::sleep(Duration::from_millis(500));
            if service
                .query_status()
                .map_or(true, |s| s.current_state == ServiceState::Stopped)
            {
                break;
            }
        }
    }
    service.delete().context("deleting the service")?;
    println!("removed service `{name}`");
    Ok(())
}

/// Entry point the Service Control Manager starts.
pub fn run(name: &str, config: PathBuf) -> Result<()> {
    SERVICE_CONFIG
        .set((name.to_string(), config))
        .map_err(|_| anyhow::anyhow!("service already running"))?;
    service_dispatcher::start(OsStr::new(name), ffi_service_main)
        .context("connecting to the Service Control Manager; `service run` is started by Windows, use `service install`")?;
    Ok(())
}
