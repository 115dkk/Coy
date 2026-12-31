//! The folders used before Coy registered tasks' projects.

use std::collections::HashSet;

use super::*;

const IMPORTED: &str = "import:folders-of-sessions";
const LIMIT: usize = 50;

fn key(path: &str) -> PathBuf {
    comparable(&share_form(Path::new(path)))
}

fn candidates(rows: Vec<ProjectRow>, mut folders: Vec<(String, i64)>) -> Vec<ProjectRow> {
    let mut known: HashSet<_> = rows.iter().map(|row| key(&row.path)).collect();
    folders.sort_by(|(a, left), (b, right)| right.cmp(left).then_with(|| a.cmp(b)));
    folders
        .into_iter()
        .filter_map(|(path, updated)| {
            let folder = Path::new(&path);
            if !folder.is_absolute() || !known.insert(key(&path)) || !(on_share(folder) || folder.is_dir()) {
                return None;
            }
            Some(ProjectRow { name: Some(folder_name(&path)), path, alias: None, hidden: false, hidden_rank: None, last_used_at: Some(updated) })
        })
        .take(LIMIT)
        .collect()
}

impl Catalog {
    /// Don't even read the sessions on the next start. A removed project stays removed.
    pub async fn import_session_folders(&self, source: impl Future<Output = Result<Vec<(String, i64)>, String>>) -> WsResult<bool> {
        if self.state.meta(IMPORTED).await.map_err(store)?.is_some() {
            return Ok(false);
        }
        let folders = source.await.map_err(|message| WsError::new(Reason::Io, message))?;
        let rows = self.state.projects().await.map_err(store)?;
        let puts = run_fallible(self.lanes.maintenance, &CancellationToken::new(), move || Ok(candidates(rows, folders))).await?;
        let imported = self
            .state
            .write(move |tx| {
                if tx.meta(IMPORTED)?.is_some() {
                    return Ok(false);
                }
                // Someone may have added, renamed or removed a project while the folders were being checked.
                let named: HashSet<_> = tx.project_paths()?.iter().map(|path| key(path)).collect();
                for row in puts {
                    if !named.contains(&key(&row.path)) {
                        tx.put_project(&row)?;
                    }
                }
                tx.put_meta(IMPORTED, "1")?;
                Ok(true)
            })
            .await
            .map_err(store)?;
        if imported && let Some(changed) = self.changed.get() {
            changed.notify_one();
        }
        Ok(imported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog(base: &Path) -> Catalog {
        let tokens = mixdog_rt::testing::tokens();
        let (state, _) = CoreState::open(tokens.sqlite_writer_thread, tokens.interactive_io, &base.join("core.sqlite")).unwrap();
        let lanes =
            Lanes { interactive: tokens.interactive_io, durability: tokens.durability_io, maintenance: tokens.maintenance_io, cpu_bulk: tokens.cpu_bulk };
        Catalog::new(state, lanes)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_newest_fifty_existing_unregistered_folders_join_once_without_markers() {
        let tmp = tempfile::tempdir().unwrap();
        let base = canonical(tmp.path()).unwrap();
        let catalog = catalog(&base);
        let path = |n: i64| base.join(n.to_string()).to_string_lossy().into_owned();
        let mut folders = vec![(path(1), 101), (path(100), 100), ("relative".into(), 99)];
        for n in 1..=54 {
            std::fs::create_dir(path(n)).unwrap();
            folders.push((path(n), n));
        }
        let removed = ProjectRow { path: path(54), hidden: true, hidden_rank: Some(0), last_used_at: None, name: None, alias: None };
        let known = ProjectRow { path: path(53), hidden: false, hidden_rank: None, last_used_at: Some(0), name: Some("kept".into()), alias: None };
        catalog
            .state
            .write(move |tx| {
                tx.put_project(&removed)?;
                tx.put_project(&known)
            })
            .await
            .unwrap();
        assert!(catalog.import_session_folders(async { Ok(folders) }).await.unwrap());
        assert!(!catalog.import_session_folders(async { panic!("already imported") }).await.unwrap());
        let rows = catalog.list().await.unwrap();
        assert_eq!(rows.len(), 51);
        assert_eq!((rows[0].name.as_deref(), rows[0].last_used_at), (Some("1"), Some(101)));
        assert_eq!(rows[1].path, path(52));
        assert_eq!(rows[49].path, path(4));
        assert_eq!(rows[50].name.as_deref(), Some("kept"));
        assert!(catalog.state.project(&path(54)).await.unwrap().unwrap().hidden);
        assert!(rows.iter().all(|row| !Path::new(&row.path).join(".coy").exists()));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_failed_step_leaves_neither_rows_nor_marker_and_retries_at_the_next_start() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().to_string_lossy().into_owned();
        let source = || std::future::ready(Ok(vec![(path.clone(), 100)]));
        {
            let first = catalog(tmp.path());
            assert!(first.import_session_folders(async { Err("list unavailable".into()) }).await.is_err());
            first.state.fail_commits();
            assert!(first.import_session_folders(source()).await.is_err());
            assert!(first.state.meta(IMPORTED).await.unwrap().is_none());
            assert!(first.list().await.unwrap().is_empty());
        }
        let second = catalog(tmp.path());
        assert!(second.import_session_folders(source()).await.unwrap());
        assert_eq!(second.list().await.unwrap()[0].path, path);
    }
}
