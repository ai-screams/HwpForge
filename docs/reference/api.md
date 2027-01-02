# API 레퍼런스 (rustdoc)

HwpForge의 전체 공개 API 문서는 docs.rs에서 확인할 수 있습니다.

- [docs.rs/hwpforge](https://docs.rs/hwpforge)

## 참고

- 이 mdBook는 개념 설명과 사용 가이드 중심입니다.
- trait, struct, enum, function의 상세 시그니처는 rustdoc이 진실입니다.
- docs.rs와 저장소 문서가 어긋나면, 공개 API 계약은 rustdoc 쪽을 먼저 확인하십시오.

## DOCX 가져오기

`ops-docx` feature의 `hwpforge::ops::convert_docx(bytes: &[u8]) -> Result<ImportOutput, OpsError>`는 본문 재편집용 HWPX를 만듭니다. `ImportOutput`은 `bytes`, `sections`, `paragraphs`, `warnings`를 담고 `meta()`는 바이트 없는 `ImportMeta`를 돌려줍니다. 문단 수는 모든 구역의 최상위 본문 문단 합입니다. 경고는 디코드·투영·출력 순서와 발생 수를 유지합니다.

`docx` feature는 `hwpforge::docx`로 디코더를 재공개합니다. HWPX 출력이 필요하면 `ops-docx`를 사용합니다. [사용 예제와 제한](../guide/docx-import.md)을 확인합니다.
