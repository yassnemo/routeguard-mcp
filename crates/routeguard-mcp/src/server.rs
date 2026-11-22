use rmcp::{RoleServer, ServiceExt, model::ErrorData, service::RequestContext, transport::stdio};
use routeguard_core::{ScanOptions, ScanResult, Workspace, errors::ScanError, scan_with_cancel};
use std::{path::PathBuf, sync::Arc};
use tokio::sync::Semaphore;

pub(crate) struct Server {
    workspace: Workspace,
    slots: Arc<Semaphore>,
}

impl Server {
    pub async fn scan(
        &self,
        project: String,
        options: ScanOptions,
        ctx: &RequestContext<RoleServer>,
    ) -> Result<ScanResult, ErrorData> {
        if project.is_empty() || project.len() > 4_096 || project.chars().any(char::is_control) {
            return Err(ErrorData::invalid_params(
                "project_path must be a bounded nonempty path",
                None,
            ));
        }
        let permit = self.slots.clone().try_acquire_owned().map_err(|_| {
            ErrorData::internal_error("Another scan is in progress; retry after it finishes", None)
        })?;
        let workspace = self.workspace.clone();
        let cancellation = ctx.ct.clone();
        let _cancel_on_drop = cancellation.clone().drop_guard();
        let project = PathBuf::from(project);
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            scan_with_cancel(&workspace, project, &options, &|| {
                cancellation.is_cancelled()
            })
        })
        .await
        .map_err(|_| ErrorData::internal_error("Scan worker did not finish", None))?
        .map_err(|error| match error {
            ScanError::Unauthorized
            | ScanError::NotDirectory
            | ScanError::UnsupportedFramework
            | ScanError::Configuration(_)
            | ScanError::Io { .. } => ErrorData::invalid_params(error.to_string(), None),
            _ => ErrorData::internal_error(error.to_string(), None),
        })
    }
}

/// Serve read-only tools over stdio within a server-authorized workspace.
pub async fn serve(workspace: Workspace) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let server = Server {
        workspace,
        slots: Arc::new(Semaphore::new(1)),
    };
    let running = server.serve(stdio()).await?;
    running.waiting().await?;
    Ok(())
}
