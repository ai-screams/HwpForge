//! Vise — HwpForge MCP Server: AI-first Korean document tools.
//!
//! Communicates via stdio (JSON-RPC 2.0). All logging goes to stderr.

#![deny(missing_docs)]

const PREVIEW_EDIT_NOTICE: &str = "When hwpforge_patch or hwpforge_fill changes content in a document with existing Hancom previews (Preview), it removes them and reports PREVIEW_REMOVED. Saving again in Hancom recreates them. Document re-encoding, such as header normalization, is outside this guarantee.";
const PREVIEW_EDIT_NOTICE_KO: &str = "기존 한컴 미리보기가 있던 문서에서 hwpforge_patch·hwpforge_fill로 내용을 실제로 바꾸면 미리보기(Preview)가 지워지고 PREVIEW_REMOVED 경고가 나옵니다. 한컴에서 다시 저장하면 미리보기가 다시 만들어집니다. 머리글 정규화 등 문서 재인코드가 필요한 경우는 이 보장 밖입니다.";

mod compat;
mod output;
mod prompts;
mod resources;
mod server;
mod tools;

use rmcp::transport::async_rw::AsyncRwTransport;
use rmcp::{RoleServer, ServiceExt};
use server::HwpForgeServer;
use tokio::io::{AsyncRead, AsyncWrite};

/// Longest accepted stdin line (32 MiB). The largest `from_json` request
/// measured on real HWPX documents was 14.7 MiB once the document
/// JSON is escaped into the request string, so this keeps twice that room
/// while bounding what one line can hold. This is a line length limit, not a
/// cap on buffer allocation or process memory (the read buffer may grow past
/// it before the line is rejected). A longer line is discarded with an error log
/// and never served, and the connection stays open. The transport keeps only
/// the first 8 KiB of the line (the whole limit, if smaller). When it reaches
/// the line's terminating newline and can recover a request `id` and `method`
/// from that prefix, it answers that id with an Invalid Request error.
/// Otherwise nothing is sent for that line, including when the input ends
/// before the newline.
const MAX_LINE: usize = 32 * 1024 * 1024;

// Keep the two limits in the measured relation: an inline payload at the tool
// limit, escaped with the growth measured on real documents (at most 1.12x),
// fits one line. This checks the constants only; input that escapes heavier
// (for example text made mostly of newlines) can still exceed the line limit
// and be dropped by the transport. 이것을 실패시키는 것: MAX_INLINE_SIZE 를 MAX_LINE 에 가깝게 올리는 것(컴파일 실패).
const _: () = assert!(output::MAX_INLINE_SIZE / 8 * 9 < MAX_LINE);

fn bounded_transport<R, W>(read: R, write: W, max_line: usize) -> AsyncRwTransport<RoleServer, R, W>
where
    R: AsyncRead + Send + Unpin,
    W: AsyncWrite + Send + Unpin + 'static,
{
    AsyncRwTransport::new(read, write).with_max_line_length(max_line)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // All logging to stderr (stdout is JSON-RPC only).
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive("hwpforge=info".parse()?),
        )
        .init();

    tracing::info!("Vise — HwpForge MCP Server v{}", env!("CARGO_PKG_VERSION"));

    let server = HwpForgeServer::new();
    let service =
        server.serve(bounded_transport(tokio::io::stdin(), tokio::io::stdout(), MAX_LINE)).await?;
    service.waiting().await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    const INIT: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}"#;
    const INITIALIZED: &str = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;

    /// Sends INIT, then a padded `ping` (id 2) of `pad` bytes, then a plain `ping` (id 3);
    /// returns `(id, error code)` for each response received before EOF, with
    /// `None` as the code of a response without an error.
    async fn responses(limit: usize, pad: usize) -> Vec<(u64, Option<i64>)> {
        let (client, server_io) = tokio::io::duplex(1 << 20);
        let (sr, sw) = tokio::io::split(server_io);
        let svc = tokio::spawn(async move {
            let service =
                HwpForgeServer::new().serve(bounded_transport(sr, sw, limit)).await.unwrap();
            service.waiting().await.unwrap();
        });
        let (cr, mut cw) = tokio::io::split(client);
        let padded = format!(
            r#"{{"jsonrpc":"2.0","id":2,"method":"ping","params":{{"pad":"{}"}}}}"#,
            "x".repeat(pad)
        );
        let ping = r#"{"jsonrpc":"2.0","id":3,"method":"ping"}"#;
        let writer = tokio::spawn(async move {
            for line in [INIT, INITIALIZED, padded.as_str(), ping] {
                cw.write_all(line.as_bytes()).await.unwrap();
                cw.write_all(b"\n").await.unwrap();
            }
            cw.shutdown().await.unwrap();
        });
        let mut lines = BufReader::new(cr).lines();
        let mut out = Vec::new();
        while let Some(l) = lines.next_line().await.unwrap() {
            let v: serde_json::Value = serde_json::from_str(&l).unwrap();
            let code = v.get("error").map(|e| e["code"].as_i64().unwrap());
            out.push((v["id"].as_u64().unwrap(), code));
        }
        writer.await.unwrap();
        svc.await.unwrap();
        out
    }

    // -32600 is the JSON-RPC Invalid Request code.
    // 이것을 실패시키는 것: bounded_transport 가 max_line 을 적용하지 않고 기본값(16 MiB)을 쓰는 변경 (id 2 가 처리되어 오류 대신 결과가 옴).
    #[tokio::test]
    async fn oversized_line_is_rejected_and_next_request_answered() {
        assert_eq!(responses(4096, 64 * 1024).await, vec![(1, None), (2, Some(-32600)), (3, None)]);
    }

    // 이것을 실패시키는 것: `with_max_line_length(0)` 처럼 한도를 지나치게 작게 적용하는 변경 (정상 길이 줄까지 버려 initialize 부터 실패함).
    #[tokio::test]
    async fn line_within_limit_is_answered() {
        assert_eq!(responses(4096, 100).await, vec![(1, None), (2, None), (3, None)]);
    }
}

#[cfg(test)]
mod preview_tests;
