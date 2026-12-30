//! Explicit DOCX to HWPX conversion.

use std::path::Path;

use hwpforge_foundation::diagnostics::OpsCode;

use crate::compat::{self, Tool};
use crate::output::{read_file_bytes, write_output_file, ToolErrorInfo};
use crate::tools::convert::ConvertData;

pub(crate) fn run_convert_docx(
    file_path: &str,
    output_path: &str,
) -> Result<ConvertData, ToolErrorInfo> {
    let bytes = read_file_bytes(file_path)?;
    let output = Path::new(output_path);
    let path_error = |error: std::io::Error| {
        ToolErrorInfo::new(
            OpsCode::FileWriteFailed,
            format!("Cannot compare output path: {error}"),
            "Check the output path and permissions.",
        )
    };
    let input = Path::new(file_path);
    if output.try_exists().map_err(path_error)?
        && std::fs::metadata(output).map_err(path_error)?.is_file()
        && std::fs::metadata(input).map_err(path_error)?.is_file()
    {
        let source = same_file::Handle::from_path(input).map_err(path_error)?;
        let target = same_file::Handle::from_path(output)
            .or_else(|_| {
                same_file::Handle::from_file(std::fs::OpenOptions::new().write(true).open(output)?)
            })
            .map_err(path_error)?;
        if source == target {
            return Err(ToolErrorInfo::new(
                OpsCode::InvalidOutputPath,
                "Input and output paths refer to the same file.",
                "Choose a different output path to preserve the DOCX source.",
            ));
        }
    }
    if !output_path.ends_with(".hwpx") {
        return Err(ToolErrorInfo::new(
            OpsCode::InvalidExtension,
            format!("Output path must end with .hwpx: {output_path}"),
            "Use a .hwpx extension for the output file.",
        ));
    }
    let out = hwpforge::ops::convert_docx(&bytes)
        .map_err(|error| compat::tool_error(Tool::ConvertDocx, error))?;
    let warnings = out.warnings.iter().map(compat::warning).collect();
    write_output_file(output_path, &out.bytes)?;
    Ok(ConvertData {
        output_path: output_path.to_owned(),
        size_bytes: out.bytes.len() as u64,
        sections: out.sections,
        paragraphs: out.paragraphs,
        warnings,
    })
}

#[cfg(test)]
#[path = "../../../hwpforge/tests/support/docx.rs"]
pub(crate) mod docx;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    // 이것을 실패시키는 것: 확장자 검사를 빼거나 입력 크기 제한을 우회하면 잘못된 파일을 수용한다.
    // 같은 경로 검사를 빼면 입력을 덮어쓰고, 공용 writer를 우회하면 출력 경로 보호가 사라진다.
    // 디코드·읽기 오류 코드를 바꾸거나 자원 한도 hint를 지우면 복구 안내가 달라진다.
    #[test]
    fn rejects_invalid_files_and_preserves_existing_output() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("input.hwpx");
        let output = dir.path().join("output.hwpx");
        let source_docx = dir.path().join("source.docx");
        std::fs::write(&source_docx, b"bad zip").unwrap();
        let source_path = source_docx.to_str().unwrap();
        assert_eq!(
            run_convert_docx(source_path, source_path).unwrap_err().code,
            "INVALID_OUTPUT_PATH"
        );
        let src = input.to_str().unwrap();
        let dst = output.to_str().unwrap();
        std::fs::write(&input, b"bad zip").unwrap();
        std::fs::write(&output, b"sentinel").unwrap();
        assert_eq!(run_convert_docx(src, "output.zip").unwrap_err().code, "INVALID_EXTENSION");
        assert_eq!(run_convert_docx("absent.docx", dst).unwrap_err().code, "FILE_NOT_FOUND");
        assert_eq!(run_convert_docx(src, src).unwrap_err().code, "INVALID_OUTPUT_PATH");
        let relative_dir = tempfile::tempdir_in(".").unwrap();
        let relative = relative_dir.path().join("source.hwpx");
        std::fs::write(&relative, b"bad zip").unwrap();
        let absolute = relative.canonicalize().unwrap();
        assert_eq!(
            run_convert_docx(relative.to_str().unwrap(), absolute.to_str().unwrap())
                .unwrap_err()
                .code,
            "INVALID_OUTPUT_PATH"
        );
        let alias = dir.path().join(".").join("input.hwpx");
        assert_eq!(
            run_convert_docx(src, alias.to_str().unwrap()).unwrap_err().code,
            "INVALID_OUTPUT_PATH"
        );
        let error = run_convert_docx(src, dst).unwrap_err();
        let expected = hwpforge::ops::convert_docx(b"bad zip").unwrap_err();
        assert_eq!(error.code, "DOCX_DECODE_FAILED");
        assert_eq!(error.message, expected.to_string());
        assert_eq!(error.hint, expected.hint().unwrap());
        assert_eq!(std::fs::read(&output).unwrap(), b"sentinel");
        std::fs::write(&input, docx::package("<w:p><w:ins/></w:p>")).unwrap();
        let error = run_convert_docx(src, dst).unwrap_err();
        assert_eq!(error.code, "DOCX_DECODE_FAILED");
        assert!(error.hint.contains("Accept all changes"));
        assert_eq!(std::fs::read(&output).unwrap(), b"sentinel");
        let limited = docx::package(&format!(
            "{}<w:p/>{}",
            "<w:smartTag>".repeat(130),
            "</w:smartTag>".repeat(130)
        ));
        std::fs::write(&input, &limited).unwrap();
        let error = run_convert_docx(src, dst).unwrap_err();
        assert_eq!(error.code, "DOCX_DECODE_FAILED");
        assert_eq!(error.hint, "Reduce the document resource named in the error and retry");
        assert_eq!(std::fs::read(&output).unwrap(), b"sentinel");
        let absent = dir.path().join("absent.hwpx");
        assert_eq!(
            run_convert_docx(src, absent.to_str().unwrap()).unwrap_err().code,
            "DOCX_DECODE_FAILED"
        );
        assert!(!absent.exists());
        std::fs::write(&input, docx::package("<w:p/>")).unwrap();
        let invalid = dir.path().join("child/../unsafe.hwpx");
        assert_eq!(
            run_convert_docx(src, invalid.to_str().unwrap()).unwrap_err().code,
            "INVALID_OUTPUT_PATH"
        );
        assert!(!dir.path().join("unsafe.hwpx").exists());
        let invalid = dir.path().join("output.hwpx/child.hwpx");
        assert_eq!(
            run_convert_docx(src, invalid.to_str().unwrap()).unwrap_err().code,
            "FILE_WRITE_FAILED"
        );
        assert_eq!(std::fs::read(&output).unwrap(), b"sentinel");
        let huge = dir.path().join("huge.docx");
        std::fs::File::create(&huge).unwrap().set_len(crate::output::MAX_FILE_SIZE + 1).unwrap();
        assert_eq!(
            run_convert_docx(huge.to_str().unwrap(), dst).unwrap_err().code,
            "INPUT_TOO_LARGE"
        );
        assert_eq!(
            run_convert_docx(dir.path().to_str().unwrap(), dst).unwrap_err().code,
            "FILE_READ_FAILED"
        );
    }

    // 이것을 실패시키는 것: canonical 경로만 비교하면 하드링크 원본을 덮어쓴다.
    #[test]
    fn hard_link_output_preserves_source_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("source.docx");
        let output = dir.path().join("alias.hwpx");
        let bytes = docx::package("<w:p/>");
        std::fs::write(&input, &bytes).unwrap();
        std::fs::hard_link(&input, &output).unwrap();
        let result = run_convert_docx(input.to_str().unwrap(), output.to_str().unwrap());
        assert_eq!(std::fs::read(&input).unwrap(), bytes);
        assert_eq!(result.unwrap_err().code, "INVALID_OUTPUT_PATH");
    }

    // 이것을 실패시키는 것: 공용 writer를 직접 쓰기로 바꾸면 symlink 대상을 덮어쓴다.
    #[cfg(unix)]
    #[test]
    fn refuses_symlink_outputs_without_touching_the_target() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("input.docx");
        let target = dir.path().join("target.hwpx");
        let output = dir.path().join("output.hwpx");
        std::fs::write(&input, docx::package("<w:p/>")).unwrap();
        std::fs::write(&target, b"sentinel").unwrap();
        std::os::unix::fs::symlink(&target, &output).unwrap();
        assert_eq!(
            run_convert_docx(input.to_str().unwrap(), output.to_str().unwrap()).unwrap_err().code,
            "INVALID_OUTPUT_PATH"
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"sentinel");
        std::fs::remove_file(&target).unwrap();
        assert_eq!(
            run_convert_docx(input.to_str().unwrap(), output.to_str().unwrap()).unwrap_err().code,
            "INVALID_OUTPUT_PATH"
        );
        assert!(!target.exists());
        // 이것을 실패시키는 것: 경로 비교 실패를 쓰기 오류 대신 잘못된 경로로 분류한다.
        std::fs::remove_file(&output).unwrap();
        std::os::unix::fs::symlink(&output, &output).unwrap();
        assert_eq!(
            run_convert_docx(input.to_str().unwrap(), output.to_str().unwrap()).unwrap_err().code,
            "FILE_WRITE_FAILED"
        );
    }

    // 이것을 실패시키는 것: 경고를 지우거나 순서를 뒤집으면 facade payload와 달라진다.
    // context를 버리거나 count를 1로 되돌리거나 요약에서 대표 경고를 빼면 손실 정보가 사라진다.
    #[tokio::test]
    async fn routed_conversion_preserves_import_payload_and_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("input.docx");
        let output = dir.path().join("output.hwpx");
        let r = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        let body = format!("<w:p><w:hyperlink xmlns:r='{r}' r:id='a'><w:r><w:t>visible</w:t></w:r></w:hyperlink><w:hyperlink w:anchor='local'><w:r><w:t>saved</w:t></w:r></w:hyperlink></w:p><w:p><w:hyperlink w:anchor='local'><w:r><w:t>again</w:t></w:r></w:hyperlink></w:p>");
        let source = docx::package_with_defaults(&body, &format!("<Relationship Id='a' Type='{r}/hyperlink' Target='https://example.org/a#part' TargetMode='External'/>"));
        std::fs::write(&input, &source).unwrap();
        let facade = hwpforge::ops::convert_docx(&source).unwrap();
        let result = crate::server::param_tests::call(
            "hwpforge_convert_docx",
            json!({"file_path": input, "output_path": output}),
        )
        .await
        .unwrap();
        assert_ne!(result.is_error, Some(true));
        let wire = serde_json::to_value(result).unwrap();
        let payload: Value =
            serde_json::from_str(wire["content"][0]["text"].as_str().unwrap()).unwrap();
        let meta = serde_json::to_value(facade.meta()).unwrap();
        assert_eq!(
            payload["data"],
            json!({"output_path":output,"size_bytes":facade.bytes.len(),"sections":meta["sections"],"paragraphs":meta["paragraphs"],"warnings":meta["warnings"]})
        );
        let loss = payload["data"]["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["code"] == "DOCX_LINK_TARGET_OMITTED")
            .unwrap();
        assert_eq!(
            loss["context"],
            json!({"format":"docx","stage":"decode","part":"body.xml","location":"hyperlink#7","loss":"hyperlink_target","action":"keep_text","count":2})
        );
        assert!(payload["summary"]
            .as_str()
            .unwrap()
            .contains(&format!("{} warning record(s)", facade.warnings.len())));
        assert!(payload["summary"]
            .as_str()
            .unwrap()
            .contains(meta["warnings"][0]["message"].as_str().unwrap()));
        assert!(payload["next"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s.as_str().unwrap().contains("hwpforge_inspect")));
        assert_eq!(std::fs::read(&output).unwrap(), facade.bytes);
    }
}
