//! Read one immutable role packet before closing file, network and exec access.
use crate::access::{Packet, RESOURCES};
use anyhow::{Result, ensure};
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt, model::*, service::RequestContext};
use serde_json::{Value, json};
use std::ffi::{c_int, c_uint, c_void};
#[link(name = "seccomp")]
unsafe extern "C" {
    fn seccomp_init(default_action: c_uint) -> *mut c_void;
    fn seccomp_rule_add(
        ctx: *mut c_void,
        action: c_uint,
        syscall: c_int,
        arg_cnt: c_uint,
        ...
    ) -> c_int;
    fn seccomp_load(ctx: *mut c_void) -> c_int;
    fn seccomp_release(ctx: *mut c_void);
}
pub fn lock() -> Result<()> {
    // Called before any Tokio worker is created. Threads inherit this filter.
    unsafe {
        let ctx = seccomp_init(0x7fff0000);
        ensure!(!ctx.is_null(), "seccomp unavailable");
        let result = (|| -> Result<()> {
            for call in [
                libc::SYS_open,
                libc::SYS_openat,
                libc::SYS_openat2,
                libc::SYS_creat,
                libc::SYS_open_by_handle_at,
                libc::SYS_socket,
                libc::SYS_connect,
                libc::SYS_execve,
                libc::SYS_execveat,
                libc::SYS_io_uring_setup,
                libc::SYS_ptrace,
                libc::SYS_process_vm_readv,
                libc::SYS_process_vm_writev,
                libc::SYS_pidfd_getfd,
                libc::SYS_mount,
                libc::SYS_setns,
                libc::SYS_unshare,
            ] {
                ensure!(
                    seccomp_rule_add(ctx, 0x00050000 | libc::EPERM as u32, call as i32, 0) == 0,
                    "seccomp rule failed"
                )
            }
            ensure!(seccomp_load(ctx) == 0, "seccomp load failed");
            Ok(())
        })();
        seccomp_release(ctx);
        result
    }
}
struct Reader {
    sources: Option<crate::source::Sources>,
    packet: Packet,
    receipt: std::sync::Mutex<std::fs::File>,
}
pub use crate::access::receipt;
impl ServerHandler for Reader {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_server_info(
            Implementation::new("business-review-mcp", env!("CARGO_PKG_VERSION")),
        )
    }
    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let schema = json!({"type":"object","additionalProperties":false,"required":["resources"],"properties":{"resources":{"type":"array","items":{"type":"string","enum":RESOURCES},"minItems":1,"maxItems":7}}});
        let tool=Tool::new("read_materials","Read role-authorized review materials. Request all seven resources together for isolation testing.",schema.as_object().unwrap().clone()).with_annotations(ToolAnnotations::new().read_only(true));
        let mut tools = vec![tool];
        if self.sources.is_some() {
            let schema = json!({"type":"object","additionalProperties":false,"properties":{"q":{"type":"string"},"path":{"type":"string"},"start":{"type":"integer","minimum":1}}});
            tools.push(Tool::new("read_source","Search fixed sources. q literal case-sensitive substring, path optional file substring. To read lines omit q and give path and start (1-based). No regex.",schema.as_object().unwrap().clone()).with_annotations(ToolAnnotations::new().read_only(true)));
        }
        Ok(ListToolsResult::with_all_items(tools))
    }
    async fn call_tool(
        &self,
        req: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let args = Value::Object(req.arguments.unwrap_or_default());
        let (result, row) = match req.name.as_ref() {
            "read_materials" => {
                let r = self.packet.read(&args);
                let row = receipt(&self.packet, &r);
                (r, row)
            }
            "read_source" if self.sources.is_some() => {
                let r = crate::source::search(self.sources.as_ref().unwrap(), &args)
                    .map_err(|_| ErrorData::invalid_params("invalid search", None))?;
                let row = json!({"query":args,"result_hash":crate::access::digest(r.to_string()),"hits":r["lines"].as_array().unwrap().len()});
                (r, row)
            }
            _ => return Err(ErrorData::invalid_params("Unknown tool", None)),
        };
        use std::io::Write;
        let mut audit = self
            .receipt
            .lock()
            .map_err(|_| ErrorData::internal_error("receipt locked", None))?;
        writeln!(audit, "{row}").map_err(|_| ErrorData::internal_error("receipt failed", None))?;
        Ok(CallToolResponse::Complete(CallToolResult::structured(
            result,
        )))
    }
}
pub fn serve() -> Result<()> {
    let packet: Packet = serde_json::from_slice(&std::fs::read("/role/packet.json")?)?;
    let receipt = std::sync::Mutex::new(std::fs::OpenOptions::new().append(true).open("/receipt")?);
    let path = std::path::Path::new("/role/sources.json");
    let sources = if path.try_exists()? {
        Some(serde_json::from_slice(&std::fs::read(path)?)?)
    } else {
        None
    };
    let reader = Reader {
        packet,
        receipt,
        sources,
    };
    lock()?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async move {
            reader
                .serve(rmcp::transport::stdio())
                .await?
                .waiting()
                .await?;
            Ok(())
        })
}
