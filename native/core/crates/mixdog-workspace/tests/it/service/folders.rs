use super::*;
use mixdog_workspace::error::WsResult;
use mixdog_workspace::service::{ManagedProjects, RecoveryUse};

struct Managed(PathBuf, PathBuf);

#[async_trait::async_trait]
impl ManagedProjects for Managed {
    async fn owner(&self, path: &str) -> Option<(String, String)> {
        Path::new(path).starts_with(&self.1).then(|| (self.0.to_string_lossy().into_owned(), self.1.to_string_lossy().into_owned()))
    }
    async fn recovery_root(&self, _: &str) -> Option<PathBuf> {
        None
    }
    async fn recovery_store(
        &self,
        _: &Path,
        _: &Path,
        _: RecoveryUse,
        _: std::pin::Pin<Box<dyn std::future::Future<Output = WsResult<Value>> + Send>>,
    ) -> WsResult<Value> {
        unreachable!()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn worked_in_registers_restores_and_touches_the_owner() {
    let env = env();
    let service = &env.service;
    let folder = env.root.join("src");
    let path = folder.to_str().unwrap();
    service.worked_in(path).await.unwrap();
    assert_eq!(service.catalog().list().await.unwrap()[0].path, path);
    assert!(folder.join(".coy/project.id").is_file());
    service.catalog().remove(path, None).await.unwrap();
    assert!(service.catalog().resolve(path).await.is_err());
    service.worked_in(path).await.unwrap();
    assert_eq!(service.catalog().resolve(path).await.unwrap(), folder);
    let checkout = env.root.with_file_name("checkout");
    std::fs::create_dir_all(checkout.join("sub")).unwrap();
    service.set_managed_projects(Arc::new(Managed(env.root.clone(), checkout.clone())));
    service.worked_in(checkout.join("sub").to_str().unwrap()).await.unwrap();
    let rows = service.catalog().list().await.unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().any(|row| Path::new(&row.path) == env.root && row.last_used_at.is_some()));
    assert!(!checkout.join(".coy").exists());
    assert!(service.worked_in("src").await.is_err());
    std::fs::remove_dir_all(&folder).unwrap();
    assert!(service.worked_in(path).await.is_err());
    assert!(!folder.exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn relay_looks_at_directories_and_gets_only_safe_refusals() {
    let env = env();
    let path = &env.root;
    std::fs::create_dir(path.join(".private")).unwrap();
    std::fs::create_dir(path.join("Zoo")).unwrap();
    std::fs::write(path.join("src/.git"), "gitdir: elsewhere").unwrap();
    let listing = call(&env, "projectFs/look", json!({"path":path})).await.unwrap();
    assert_eq!(
        listing,
        json!({"path":path,"parent":path.parent(),"name":"project","truncated":false,"folders":[
            {"name":"src","path":path.join("src"),"git":true}, {"name":"Zoo","path":path.join("Zoo"),"git":false}
        ]})
    );
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("src", path.join("link")).unwrap();
        std::os::unix::fs::symlink("missing", path.join("broken")).unwrap();
        std::os::unix::fs::symlink("a.txt", path.join("file")).unwrap();
        let listing = call(&env, "projectFs/look", json!({"path":path})).await.unwrap();
        assert_eq!(listing["folders"].as_array().unwrap().len(), 3);
        assert_eq!(listing["folders"][0], json!({"name":"link","path":path.join("link"),"git":true}));
        let target = call(&env, "projectFs/look", json!({"path":path.join("link")})).await.unwrap();
        assert_eq!(target["path"], json!(path.join("src")));
        std::os::unix::fs::symlink("loop", path.join("loop")).unwrap();
        let denied = call(&env, "projectFs/look", json!({"path":path.join("loop")})).await.unwrap_err();
        assert!(matches!(denied, CoreError::PermissionDenied { origin: Origin::Relay, .. }));
    }
    for (leaf, expected) in [("missing", "pathMissing"), ("a.txt", "notADirectory")] {
        let error = call(&env, "projectFs/look", json!({"path":path.join(leaf)})).await.unwrap_err();
        let CoreError::DomainError { code, message, .. } = error else { panic!("{error:?}") };
        assert_eq!(code.as_deref(), Some(expected));
        let message = message.unwrap();
        assert!(!message.contains(leaf) && !message.contains("os error"));
    }
    let error = call(&env, "projectFs/look", json!({"path":"relative"})).await.unwrap_err();
    assert!(matches!(error, CoreError::InvalidParams { .. }));
    let places = call(&env, "projectFs/places", json!({})).await.unwrap();
    assert!(places["places"].is_array());
}
