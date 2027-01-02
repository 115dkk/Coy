use super::*;

pub(super) fn answer(program: &str, request: &SpawnRequest) -> (i32, OutputStream, String) {
    assert_eq!(request.time_limit, Some(std::time::Duration::from_secs(15)));
    assert_eq!(Path::new(program).parent().unwrap(), request.cwd.as_path());
    (0, OutputStream::Stdout, "Available devices:\n  Vulkan0: Test card (8192 MiB, 7100 MiB free)\n".into())
}

#[tokio::test]
async fn a_windows_update_replaces_the_other_build_at_the_same_version() {
    let tmp = tempfile::tempdir().unwrap();
    let manifest = crate::local_provider::more_models::manifest();
    let pin = manifest["runtime"]["version"].as_str().unwrap();
    seed_runtime_at(tmp.path(), pin);
    let fetcher = Arc::new(FakeFetcher::default());
    let procs = FakeProcesses::new();
    let provider = build_provider(tmp.path(), "win32-x64-vulkan", fetcher.clone(), procs.clone(), Arc::new(FakeLauncher::default()));
    provider.wait_startup_ready().await;
    let folder = provider.catalog.runtime_directory();
    fs::write(folder.join("old.dll"), b"old").unwrap();
    provider
        .catalog
        .write_runtime_state_blocking(&RuntimeInstallState {
            schema: 1,
            active: Some(RuntimeSlot { version: pin.into(), release: None, executable: "llama-server.exe".into() }),
            ..Default::default()
        })
        .unwrap();
    let status = provider.status().await.unwrap();
    assert_eq!(status["runtime"]["installed"], false);
    let hw = provider.hardware().detect(false).await;
    assert!(hw.supported && hw.gpus.is_empty());
    assert_eq!(procs.device_calls.load(Ordering::SeqCst), 0);
    assert_eq!(status["hardware"]["supported"], true);
    assert_eq!(status["runtime"]["backend"], "Vulkan");
    let name = manifest["runtime"]["platforms"]["win32-x64-vulkan"]["assets"][0]["name"].as_str().unwrap();
    let url = "https://example.test/server.zip";
    let release = json!({"tag_name":pin, "assets":[{"name":name, "browser_download_url":url, "size":3, "digest":format!("sha256:{}",sha256_hex(b"zip"))}]});
    fetcher.set(format!("{LLAMA_CPP_RELEASES_API_BASE}/releases/latest"), 200, release.to_string());
    fetcher.set(url, 200, b"zip".to_vec());
    procs.register_archive(name, vec![("llama-server.exe", b"vulkan")]);
    provider.check_runtime_update().await.unwrap();
    let after = provider.install_runtime_update_inner(None, false, Arc::new(|_| {}), CancellationToken::new(), None).await.unwrap();
    assert_eq!(after["runtime"]["installed"], true);
    assert_eq!(after["runtime"]["canRevert"], false);
    assert!(!folder.join("old.dll").exists());
    assert_eq!(fs::read(folder.join("llama-server.exe")).unwrap(), b"vulkan");
    assert!(provider.catalog.read_runtime_state_blocking("win32-x64-nvidia").active.is_none());
    let hw = provider.hardware().detect(false).await;
    assert!(hw.supported && !hw.checking);
    assert_eq!(hw.gpus[0].uuid, "Vulkan0");
    let status = provider.status().await.unwrap();
    let hardware: mixdog_protocol::LocalHardware = serde_json::from_value(status["hardware"].clone()).unwrap();
    let selected: mixdog_protocol::LocalModel = serde_json::from_value(status["recommendation"].clone()).unwrap();
    assert!(hardware.memory.is_some());
    assert_eq!(selected.fit, Some(mixdog_protocol::LocalModelFit::Gpu));
    assert_eq!(procs.device_calls.load(Ordering::SeqCst), 1);
    let (entry, _) = crate::local_provider::provider::tests::install_fake_model(&provider, b"weights").await;
    provider.ensure_server(entry["id"].as_str().unwrap(), None).await.unwrap();
    assert_eq!(provider.server.status()["gpu"]["uuid"], "Vulkan0");
    assert_eq!(procs.device_calls.load(Ordering::SeqCst), 2);
    provider.server.stop().await.unwrap();
}

#[tokio::test]
async fn a_linux_update_finds_the_tarball_and_its_versioned_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let fetcher = Arc::new(FakeFetcher::default());
    let provider = build_provider(tmp.path(), "linux-x64-vulkan", fetcher.clone(), FakeProcesses::new(), Arc::new(FakeLauncher::default()));
    let release = json!({"tag_name":"b14000", "assets":[{"name":"llama-b14000-bin-ubuntu-vulkan-x64.tar.gz", "browser_download_url":"https://example.test/archive", "size":3, "digest":format!("sha256:{}",sha256_hex(b"tar"))}]});
    fetcher.set(format!("{LLAMA_CPP_RELEASES_API_BASE}/releases/latest"), 200, release.to_string());
    let candidate = crate::local_provider::assets::check_stable_runtime_release_from(
        LLAMA_CPP_RELEASES_API_BASE,
        &provider.catalog,
        fetcher.as_ref(),
        "linux-x64-vulkan",
        &CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(candidate.executable, "llama-b14000/llama-server");
    assert_eq!(candidate.backend, "Vulkan");
}
