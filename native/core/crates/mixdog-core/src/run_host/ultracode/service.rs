//! `ultracode/*`: what clients ask of the runs, whichever session's they are.

use async_trait::async_trait;
use mixdog_app_protocol::v2::ultracode::UltracodeListParams;
use mixdog_app_protocol::v2::ultracode::UltracodeListResponse;
use mixdog_app_protocol::v2::ultracode::UltracodeReadParams;
use mixdog_app_protocol::v2::ultracode::UltracodeReadResponse;
use mixdog_app_protocol::v2::ultracode::UltracodeStopParams;
use mixdog_core_api::CoreError;
use mixdog_core_api::CoreRequest;
use mixdog_core_api::DomainService;
use mixdog_core_api::Reply;
use mixdog_core_api::ids::ConnectionId;
use mixdog_core_api::ids::Method;
use mixdog_core_api::ids::ThreadId;
use mixdog_core_api::service::Admit;
use mixdog_core_base::support::decode;
use mixdog_core_base::support::failed;
use mixdog_core_base::support::wrong_method;
use serde_json::Value;
use serde_json::json;

use super::Runs;
use super::record::Record;
use super::record::State;

const LIST: &str = "ultracode/list";
const READ: &str = "ultracode/read";
const STOP: &str = "ultracode/stop";

pub struct UltracodeService(pub Runs);

impl UltracodeService {
    async fn run(&self, id: &str) -> Result<Record, CoreError> {
        self.0.read(id).await.map_err(refused)?.ok_or_else(|| refused(format!("There is no run {id}.")))
    }

    async fn read(&self, id: &str) -> Result<UltracodeReadResponse, CoreError> {
        let record = self.run(id).await?;
        let script = self.0.script(id).await.map_err(refused)?;
        Ok(UltracodeReadResponse { thread_id: ThreadId::from(record.thread_id.as_str()), run: record.view(), script, log: Record::shown_lines(&record.log) })
    }
}

fn refused(why: String) -> CoreError {
    failed("ultracode", why)
}

#[async_trait]
impl DomainService for UltracodeService {
    fn methods(&self) -> &'static [&'static str] {
        &[LIST, READ, STOP]
    }

    async fn call(&self, req: CoreRequest) -> Result<Reply, CoreError> {
        let value = match req.method.as_str() {
            LIST => {
                let UltracodeListParams { thread_id } = decode(&req)?;
                let runs = self.0.list(&thread_id).await.map_err(refused)?;
                json!(UltracodeListResponse { runs: runs.iter().map(Record::view).collect() })
            }
            READ => {
                let UltracodeReadParams { run_id } = decode(&req)?;
                json!(self.read(&run_id).await?)
            }
            STOP => {
                // The same run stopped twice is stopped, so the operation needs no receipt.
                let UltracodeStopParams { run_id, .. } = decode(&req)?;
                if self.run(&run_id).await?.state == State::Running {
                    self.0.stop(&run_id, true).await;
                }
                json!(self.run(&run_id).await?.view())
            }
            other => return Err(wrong_method("ultracode", other)),
        };
        Ok(Reply::Value(value))
    }

    fn notify(&self, _: Method, _: Value, _: ConnectionId) -> Admit {
        Admit::Accepted
    }
}
