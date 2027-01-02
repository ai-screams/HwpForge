# Releasing HwpForge

**워크스페이스 릴리스**는 **[release-plz](https://release-plz.dev/)** 가 소유한다. 사람이 직접 버전을
올리거나 `v*` 태그를 찍거나 `cargo publish` 하지 **않는다**. 사람이 하는 일은 단 하나:
**release-plz가 만든 "Release PR"을 리뷰하고 머지**하는 것.

**예외는 하나뿐이다.** Python 전용 긴급 수정에 붙이는 `py-v*` 태그는 사람이 직접 만든다 (§9.3). 접두사가 다르고 Rust 크레이트 버전을 건드리지 않으므로 release-plz 와 충돌하지 않는다. 이 예외를 워크스페이스 `v*` 태그로 일반화하지 말 것 — `v*` 는 여전히 release-plz 만 찍는다.

> 설정 위치: `.github/workflows/release-plz.yml` (자동화) · `release-plz.toml` (정책) ·
> `.github/workflows/npm-publish.yml` (MCP npm 배포) · `.github/workflows/pages.yml` (문서 배포).

---

## 1. 전체 흐름

```mermaid
flowchart TD
    A["feature PR 머지<br/>(버전 안 올림 · conventional commit)"] --> B["push to main"]
    B --> C["release-plz.yml 실행<br/>(release-plz-release + release-plz-pr 병렬)"]
    C --> E["release-plz release-pr<br/>다음 Release PR 생성/갱신<br/>(버전 bump + CHANGELOG)"]
    E --> F["사람: Release PR 리뷰 & 머지"]
    F --> G["push to main (Release PR)"]
    G --> H["release-plz release<br/>crates.io publish + git 태그"]
    H --> I["umbrella hwpforge<br/>GitHub Release + v{version} 태그"]
    I --> J["npm-publish.yml<br/>hwpforge-mcp 5타깃 npm 배포"]
    I --> K["pages.yml<br/>mdBook 문서 배포"]
```

**두 단계로 나뉘는 게 핵심이다.** 평소 feature PR을 머지하면 release-plz가 _Release PR을
열어두기만_ 한다(아직 릴리스 아님). 그 **Release PR을 머지하는 순간**에야 실제 publish·태그·
GitHub Release가 일어난다.

---

## 2. 개발자가 할 일

1. **conventional commit** 으로 작업한다 (아래 §3). feature PR에서는 **버전을 만지지 않는다.**
2. PR을 main에 머지한다.
3. release-plz가 자동으로 **Release PR**(라벨 `release`)을 열거나 갱신한다.
   - 누적된 커밋으로 다음 버전을 계산하고 (`semver_check = true` → cargo-semver-checks로
     breaking 여부 판정), `CHANGELOG.md` 를 갱신한다.
4. 릴리스할 준비가 되면 **Release PR을 리뷰하고 머지**한다.
5. 나머지(crates.io publish, 태그, GitHub Release, npm, 문서 배포)는 전부 자동.

> ⚠️ **버전·태그를 손으로 만들지 말 것.** `0.6.0`/per-crate 태그는 모두 release-plz 산출물이다.
> 손으로 찍으면 release-plz 상태와 어긋나 자기비교·중복 publish 등 사고가 난다.

---

## 3. 커밋 규칙 (릴리스·CHANGELOG를 결정)

릴리스를 트리거하는 타입 (`release-plz.toml` `release_commits`):
`feat` · `fix` · `perf` · `refactor` (+ 임의의 `type!:` breaking).

CHANGELOG 그룹 매핑 (`commit_parsers`):

| 타입                                | CHANGELOG 섹션 | 릴리스 트리거 |
| ----------------------------------- | -------------- | ------------- |
| `feat`                              | Added          | ✅            |
| `fix`                               | Fixed          | ✅            |
| `perf`                              | Performance    | ✅            |
| `refactor`                          | Changed        | ✅            |
| `doc`                               | Documentation  | ❌ (그룹만)   |
| `style`·`test`·`chore`·`ci`·`build` | (skip)         | ❌            |

예외: release-plz는 자기 커밋 없이 올리는 크레이트 가운데 일부에 `chore: updated the following local packages: …`(로컬 의존성이 바뀐 경우) 또는 `chore: updated workspace version` 커밋 하나를 만들어 넣는다. 이 둘은 건너뛰지 않고 Changed로 남긴다. 건너뛰면 그 크레이트에는 새 버전 절이 생기지 않고, 제목 아래에 `## [Unreleased]`가 있는 CHANGELOG에는 그 자리에 CHANGELOG 머리말이 한 번 더 들어간다(release-plz 0.4.3).

**Breaking change 표기** — 둘 중 하나로 _명시_ 해야 release-plz가 메이저급 bump를 잡는다:

- 제목에 `!`: `feat(core)!: ...`, `refactor(foundation)!: ...`
- 또는 footer: `BREAKING CHANGE: ...`

> 비표준 타입으로 breaking을 낼 때(예: `docs!:`)도 **`type!:` 형태를 쓰는 게 안전**하다
> (`release-plz.toml` 주석 참고). breaking을 안 적으면 0.x에서 patch로 잘못 bump될 수 있다.

---

## 4. 무엇이 어디로 배포되나

| 크레이트                | crates.io         | git 태그       | 비고                                                           |
| ----------------------- | ----------------- | -------------- | -------------------------------------------------------------- |
| `hwpforge` (umbrella)   | ✅                | `v{version}`   | **유일하게 GitHub Release 생성** → npm/pages 트리거            |
| `hwpforge-foundation`   | ✅                | `…-v{version}` |                                                                |
| `hwpforge-core`         | ✅                | `…-v{version}` |                                                                |
| `hwpforge-blueprint`    | ✅                | `…-v{version}` |                                                                |
| `hwpforge-smithy-hwpx`  | ✅                | `…-v{version}` |                                                                |
| `hwpforge-smithy-docx`  | 첫 게시 확인 필요 | `…-v{version}` | DOCX 입력 디코더. 이름·권한·공개 표면·패키지 검사 후 자동 게시 |
| `hwpforge-smithy-md`    | ✅                | `…-v{version}` |                                                                |
| `hwpforge-bindings-mcp` | ✅                | `…-v{version}` | npm `@hwpforge/mcp` 바이너리는 npm-publish.yml가 별도 배포     |
| `hwpforge-smithy-hwp5`  | ❌                | ❌             | `release=false, publish=false`                                 |
| `hwpforge-bindings-cli` | ❌                | ❌             | `release=false, publish=false`                                 |
| `hwpforge-bindings-py`  | ❌                | ❌             | `release=false, publish=false` — 배포는 PyPI (§9)              |
| `hwpforge-smithy-pdf`   | ❌                | ❌             | Cargo.toml `publish = false`, `release-plz.toml` 에 항목 없음  |
| `hwpforge-convert`      | ❌                | ❌             | Cargo.toml `publish = false`, `release-plz.toml` 에 항목 없음  |

### 새 크레이트의 첫 게시

`hwpforge-smithy-docx`는 DOCX 공개 릴리스의 의존성으로 게시합니다. 첫 게시도 기존 자동 Release PR·게시 경로를 따릅니다. 수동 버전 변경·태그·빈 크레이트 게시로 이름을 선점하지 않습니다. 다음 항목이 확인되기 전에는 게시하지 않습니다.

| 순서 | 담당          | 확인 항목과 기록                                                                                                                                                                                                     |
| ---- | ------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1    | 구현자        | `name`, description, crate README, license, repository, homepage, documentation, keywords, categories, MSRV를 검토합니다. `version.workspace`와 내부 의존 버전 요구가 통합 시 workspace 버전과 일치하는지 확인합니다 |
| 2    | 구현자·조정자 | 공개 항목·서명·feature·재공개 경로·non-exhaustive를 실제 소스와 rustdoc으로 대조하고 목록을 보관합니다. 내부 링크 판정기 등 비공개 구현이 노출되지 않는지 확인합니다                                                 |
| 3    | 구현자        | `cargo package --list -p hwpforge-smithy-docx --allow-dirty`로 README·src·필요 자료를 확인합니다. 외부 DOCX/PDF·산출물·비공개 자료가 없는지 목록을 보관합니다. 목록 검사는 압축·빌드 검증이 아닙니다                 |
| 4    | 사용자        | crates.io 이름 `hwpforge-smithy-docx`의 사용 가능 여부 또는 소유권을 확인합니다. 사용 가능 확인 뒤에도 첫 게시 전 선점될 수 있습니다                                                                                 |
| 5    | 사용자        | CI의 `CARGO_REGISTRY_TOKEN` 소유 계정·만료·패키지 제한과 새 이름의 최초 게시 권한을 확인합니다. 값은 기록하지 않고 담당·확인 시각·결과만 남깁니다                                                                    |
| 6    | 구현자·조정자 | 공개 표면·파일 목록 점검 뒤 게시 없는 dry-run으로 압축·재추출·빌드를 검증합니다. `--no-verify`로 통과 처리하지 않습니다. facade `ops-docx`와 MCP 패키지의 소비도 같은 소스에서 확인합니다                            |
| 7    | 조정자        | Release PR의 대상·의존 순서·버전을 검토합니다. 새 crate → facade → MCP 순서와 umbrella·npm·Python 버전을 대조하고 품질·표본·시각 판정 차단을 해소합니다                                                              |
| 8    | 사용자·조정자 | Release PR 승인·머지 후 자동 게시 결과를 관찰합니다. crates.io·npm·PyPI를 확인하고 깨끗한 환경에서 decoder/ops, MCP 도구 목록·변환, Python wheel/sdist의 `convert_docx`, CLI `convert-docx`를 확인합니다             |

공개 표면 목록에는 `decode_docx`, `DocxDecoded`의 네 필드, `DocxResult`, `DocxError`의 모든 공개 변형·trait 구현, `DocxWarning`의 모든 공개 변형·메서드를 포함합니다. facade의 `docx` 재공개와 `ops-docx`의 `convert_docx`·`ImportOutput`·`ImportMeta`도 함께 확인합니다.

release-plz의 `release`·`publish` 기본값은 켜짐이며, 별도 package 항목이 없는 smithy-docx는 workspace의 `git_release_enable = false`를 상속합니다. 같은 기본값을 반복하는 설정은 넣지 않습니다. GitHub Release는 umbrella만 만듭니다.

| 첫 게시 판정          | 필요한 증거                                                                                     |
| --------------------- | ----------------------------------------------------------------------------------------------- |
| 공개 표면·패키지 목록 | 검토한 소스 식별자·항목 목록·실제 package 파일 목록                                             |
| 이름·최초 게시 권한   | 사용자 확인 결과·시각·담당, 토큰 값 제외                                                        |
| dry-run·소비          | 실행 로그와 성공 또는 제한 사유. dry-run은 업로드하지 않으며 최초 게시 권한을 보장하지 않습니다 |
| 게시 후 설치          | 실제 레지스트리 버전과 깨끗한 소비 환경의 호출 결과                                             |

레지스트리에 없는 내부 의존 버전으로 검증이 제한되면 로컬 소비 결과와 실패 로그를 남기고 **레지스트리 소비 미확인**으로 구분합니다. dry-run을 위해 게시하거나 버전을 낮추지 않습니다. 이름·권한 미확인, 미실행 dry-run·설치 검증을 합격으로 바꾸지 않습니다.

- **npm**: umbrella의 GitHub Release `published` → `npm-publish.yml` 가 `hwpforge-mcp` 5타깃을
  빌드하고(게시 권한 없음, 의존성은 첫 job 이 한 번 푼 `Cargo.lock` 을 다섯 빌드가 `--locked` 로 같이 쓴다),
  게시 job 하나가 플랫폼 패키지 5개와 base `@hwpforge/mcp`(optionalDependencies)를
  올린다. base 는 `next` 로 올린 뒤 여섯 버전이 레지스트리에 모두 보이면 `latest` 로 옮긴다.
  플랫폼 패키지는 `latest` 로 올리되, 손으로 다시 게시한 버전이 그 패키지의 `latest` 보다 낮으면
  `backfill` 로 올려 `latest` 를 그대로 둔다.
- **PyPI**: 같은 Release `published` → `pypi-publish.yml` 가 `hwpforge` wheel 5개 + sdist 배포
  (§9). `hwpforge-bindings-py` 크레이트 자체는 crates.io 에 올라가지 않는다 — Python 배포
  채널은 PyPI 하나뿐이다.
- **문서**: 실제 릴리스가 생겼을 때만(`releases_created == true`) `pages.yml` 가 mdBook 배포.

> 표 마지막 두 행은 `release-plz.toml` 에 항목이 없어 설정만으로는 태그 여부를 단정할 수 없었는데,
> `0.16.5`·`0.16.6` 두 릴리스의 태그 목록(`git ls-remote --tags origin | grep 'v0.16.6$'`)에
> 둘 다 없고 umbrella `v{version}` + 위 여섯 크레이트 태그만 있었다 — Cargo.toml `publish = false`
> 인 크레이트는 release-plz 가 태그도 만들지 않는다.

---

## 5. 0.x SemVer 규칙

`1.0.0` 이전에는 **마이너 자리가 메이저 역할**이다.

- breaking change → **마이너** bump (`0.6.x → 0.7.0`)
- 호환 추가/수정 → **패치** bump (`0.6.0 → 0.6.1`)

release-plz가 cargo-semver-checks로 이를 자동 판정하므로, breaking을 커밋에 제대로
표기(§3)하기만 하면 버전은 알아서 맞춰진다.

> **SemVer 검사를 ci.yml에 standalone 게이트로 다시 넣지 말 것.** release-plz가 이미
> 소유한다. feature PR은 버전을 안 올리는 모델이라, "HEAD vs 최신 태그" 게이트는 breaking
> feature PR마다 영원히 빨강이 된다 (PR #78에서 이 이유로 제거함).

---

## 6. 사전 조건 (시크릿)

| 시크릿                       | 용도                                              |
| ---------------------------- | ------------------------------------------------- |
| `APP_ID` + `APP_PRIVATE_KEY` | release-plz용 GitHub App 토큰 (PR 생성·태그 push) |
| `CARGO_REGISTRY_TOKEN`       | crates.io publish                                 |
| (없음 — npm 은 OIDC)         | `@hwpforge/*` npm 배포는 Trusted Publishing       |

---

## 7. 다음 릴리스 때 알아둘 것 (체크리스트)

- [ ] **버전/태그를 손대지 않는다.** Release PR 머지만 한다.
- [ ] **crates.io 에 게시하는 크레이트(§4 표)마다 CHANGELOG 에 새 버전 절이 있는지 본다.** `hwpforge-foundation` 은 로컬
      의존성이 없어, 릴리스 대상 커밋(`release-plz.toml` 의 `release_commits`)이 없으면 release-plz 가 절을 만들지 않는다.
      그래도 워크스페이스 버전이 함께 올라 crates.io 에는 게시되므로 절을 손으로 넣는다. 지난 버전 뒤 foundation 의 코드가
      그대로면 "워크스페이스 버전을 맞춘다. 이 크레이트 자체의 구현 변경은 없다." 한 줄을, 대상이 아닌 커밋(`chore`·`test` 등)으로
      바뀐 것이 있으면 그 내용을 쓴다. 다른 크레이트에 자동으로 생기는 `updated the following local packages: …` 줄도 한국어
      문장으로 바꾼다.
- [ ] **CHANGELOG의 한글(CJK) 표.** 편집 후 dprint pre-commit이 거부하면
      `dprint fmt CHANGELOG.md` 수동 실행 → 재-stage.
- [ ] **breaking은 반드시 `type!:` 로 표기.** 안 하면 0.x에서 patch로 잘못 bump.
- [ ] **로컬에서 태그 기반 검증 시 `git fetch --tags` 먼저.** 로컬 클론에 최신 태그가
      없으면 잘못된 baseline으로 거짓 통과한다 (PR #78에서 겪은 함정).
- [ ] **문서의 설치 버전을 올린다.** release-plz 는 Cargo 파일과 CHANGELOG 만 고치므로 `hwpforge = "0.16"` 같은 안내는 그대로 남고, 0.x 의 caret 은 마이너를 넘지 않아 복사한 사용자가 옛 버전을 받는다. `git grep -n '"0\.1[0-9]"' -- README.md docs` 로 찾아 Release PR 전에 고친다.
- [ ] **release 전 `make ci-full` + `make py-all` 통과 확인** (release-plz.yml 은 preflight 없이 곧바로 release job 을 돌리므로, 로컬에서 먼저 막는 게 유일한 사전 방어선). `make ci` 는 `ci-fast` 별칭이라 coverage 와 MSRV 가 빠지고, `make ci-full` 도 그 둘만 더한다 — CI 의 Docs Build 는 `make site-check`, Python 은 `make py-all` 로 로컬에서 따로 돌릴 수 있다. 로컬 타깃이 없는 것은 Workflow Lint 뿐이므로 그 레인은 머지 큐 실행 결과로 확인한다.
- [ ] umbrella만 GitHub Release를 만든다 — npm/pages는 거기에 매달려 있다. umbrella가
      bump되지 않으면 npm·문서 배포도 안 일어난다는 점을 기억.

---

## 8. 운영 함정 (실사고 기반 — CLAUDE.md 에서 이관)

- **Merge queue 활성** — `gh pr merge --squash`(특히 `--delete-branch`) 거부됨. GraphQL `enqueuePullRequest(input:{pullRequestId})` mutation 으로 큐에 넣을 것 (`mergeStateStatus=CLEAN` 이후에만 성공 — BLOCKED/UNSTABLE 중엔 대기). 큐가 PR당 CI 재실행 후 자동 머지. 머지 방식은 **squash**(2026-10-23부터, linear history 필수) — PR 제목이 main 커밋 제목, PR 본문이 커밋 본문이 되므로 release-plz 는 **PR 제목의** conventional type·`!` 로 릴리스와 semver 를 정하고 CHANGELOG 는 PR 당 한 줄이다(Release PR 에서 손 보완). 큐 방식은 classic branch protection 설정이라 API 로 바꿀 수 없다(Settings → Branches → main → Require merge queue). 큐 상태 = `repository.mergeQueue(branch:"main").entries`.
- **inter-crate 의존성 요구는 워크스페이스 버전 그대로의 caret 요구(`version = "0.17.1"` 꼴)로 둔다 — `"0"`·범위(`">=0.17.0, <1"`)로 바꾸지 말 것.** release-plz 0.3.172 이상은 Release PR 에서 이 요구를 새 버전(예: `"0.18.0"`)으로 다시 쓴다(2026-10-26 로컬 재현: core 에만 breaking 커밋이 있어 foundation 이 "already up to date" 인 경우에도 27줄 전부 재작성, `cargo metadata` 통과). release-plz 는 Exact·Tilde·Caret·Wildcard 요구만 다시 쓸 수 있고 `>=`·`<` 가 있으면 `Support for modifying >=… is currently unsupported` 로 Release PR 생성이 죽는다. 예전의 `"0"` 은 Cargo.lock 에 옛 core 가 고정된 이용자가 crate 하나만 새 마이너로 올리면 breaking 변경 때문에 컴파일이 깨져서 버렸다. 재작성이 빠지면 `crates/hwpforge/tests/dep_version_floor.rs` 가 워크스페이스 버전과 다른 요구를 잡는다. (0.3.159 시절의 "커밋 없는 베이스 crate 를 못 올린다" 문제는 PR #94 참고 — 0.3.172 에서는 재현되지 않았다.)
- **breaking/릴리스 트리거 커밋의 2대 필수 조건** (0.16.0 3막 사고): (1) subject 는 `type(scope)!:` (**`type!(scope):` 는 release_commits regex 불일치로 통째 무시**) (2) **대상 크레이트의 파일을 실제로 변경해야** 함 — 커밋→패키지 귀속은 변경 파일 경로 기반이라 빈 커밋·publish=false 크레이트만 건드린 PR 은 발화하지 않는다.
- **릴리스 완주 판정**: GitHub Release 는 release-plz 실행 **도중** 먼저 게시되고, 그 이벤트가 npm-publish 와 pypi-publish 를 **함께** 트리거한다 → release-plz·npm-publish·pypi-publish **셋 다 success** + 세 레지스트리 실측까지 확인해야 완료: sparse index(`index.crates.io/hw/pf/<crate>`) · npm(`curl -s https://registry.npmjs.org/@hwpforge%2fmcp | jq '.["dist-tags"].latest'` 이 새 버전) · PyPI(`curl -s https://pypi.org/pypi/hwpforge/json | jq '.info.version, (.urls[].filename)'` — 버전이 맞고 파일이 wheel 5 + sdist 인지). **Release PR 생성 여부도 실측**: release-plz 로그의 `release_pr_output` 이 `{"prs":[]}` 면 미발화 (0.16.0 사고 — 2회 미발화 후 발견).
- **publish 검증**: crates.io API 는 샌드박스에서 막힐 수 있음 → sparse index `index.crates.io/hw/pf/<crate>` 로 확인.
- **release-plz 디버깅은 로컬 프리빌트로 재현** (CI 머지 사이클로 추측 금지): `gh release download release-plz-v0.3.172 --repo release-plz/release-plz` + 깨끗한 clone 에서 `release-plz update`. `{{ release_link }}` 는 로컬 렌더 실패 → 임시 제거 후 실험. (`release-plz-v0.3.172` 은 **CLI**(`release-plz/release-plz`) 릴리스 태그이며, `.github/workflows/release-plz.yml` 이 고정하는 `release-plz/action@…v0.5.142` 의 `action.yml` 기본 입력 `version` 값이다 — action 을 올리면 그 `action.yml` 의 기본값을 다시 확인할 것: `gh api 'repos/release-plz/action/contents/action.yml?ref=<SHA>'`.)
- **npm 은 Trusted Publishing(OIDC) 전용**: `@hwpforge/mcp` 와 플랫폼 패키지 5개가 npmjs.com Settings → Trusted Publisher 에서 `ai-screams/HwpForge` · `npm-publish.yml` · Allow `npm publish` 를 신뢰한다(2026-10-01 등록, environment 없음). `@hwpforge/mcp` 는 `latest` 를 옮기려고 Allow `npm dist-tag` 도 켠다(npm CLI 11.21.0 이상이 필요하고 워크플로가 설치한다). 워크플로는 토큰을 넘기지 않으므로, 이 신뢰가 없는 패키지는 publish 단계에서 실패한다. 새 플랫폼 패키지를 추가하면 그 패키지에도 같은 신뢰를 등록해야 한다. 2026-10-01 등록 때는 설정을 고칠 수 없어 지우고 다시 만들어야 했다. 다시 만들 때는 릴리스가 돌지 않을 때, 저장소·워크플로 파일·environment 없음·Allow `npm publish` 를 그대로 둔다.
- **npm 은 게시를 비동기로 처리한다**: `npm publish` 가 끝나도 몇 분 동안(0.20.3 에서 약 6분) 그 버전이 보이지 않는다. 그래서 base 는 `next` 로 먼저 올리고 여섯 버전이 모두 보인 뒤 `latest` 로 옮긴다. `next` 는 승격 전 후보 표시일 뿐이라 `latest` 와 늘 같지 않고, 옛 버전을 손으로 게시하면 뒤로 가며, 처리 중에는 `@next` 설치가 플랫폼 패키지를 받지 못할 수 있다. 판정은 `curl -s https://registry.npmjs.org/@hwpforge%2fmcp` 의 `dist-tags` 로.
- **npm 실패 복구**: 아래 표의 `latest` 는 base `@hwpforge/mcp` 의 태그다. "Re-run failed jobs" 는 원래 실행이 쓴 워크플로 파일로 돌고, 이미 보이는 패키지는 건너뛴다. 재실행이 이전 attempt 의 artifact 를 받는지는 npm 쪽에서 아직 확인하지 못했다. 이 구조를 처음 쓸 때는 옛 워크플로의 게시 실행이 진행 중이 아니어야 한다(옛 실행은 게시 job 직렬화에 들어가지 않는다).

| 상황                                              | 상태                                                                   | 복구                                                                                               |
| ------------------------------------------------- | ---------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------- |
| 빌드 실패                                         | 이 실행은 새로 게시하지 않음                                           | 일시 실패면 Re-run failed jobs, 워크플로 원인이면 main 에서 고친 뒤 `workflow_dispatch`(태그 입력) |
| 게시 도중 실패, 대기 25분 초과, 승격 요청 전 실패 | 이 실행은 `latest` 를 바꾸지 않음, 일부 패키지는 게시됐을 수 있음      | Re-run failed jobs                                                                                 |
| 승격 요청 뒤 실패·취소·timeout                    | `latest` 반영 여부 미확정                                              | `dist-tags` 확인 뒤 재실행(승격 단계가 다시 읽어 같으면 끝, 더 높으면 건너뜀, 낮으면 옮김)         |
| 게시가 접수됐지만 아직 안 보일 때 재실행          | 같은 버전 중복 게시가 거부되어 실패                                    | 몇 분 뒤 다시 재실행                                                                               |
| 게시 job 이 다른 버전 실행에 밀려 대기 중 취소    | 이번 attempt 는 새로 게시하지 않음, 이전 attempt 의 게시 상태는 그대로 | `workflow_dispatch`                                                                                |
| 재실행이 이전 artifact 를 못 받음, 보관 7일 지남  | 변화 없음                                                              | main 에서 `workflow_dispatch`(다시 빌드)                                                           |
| 이 구조 이전에 만들어진 실행                      | 재실행하면 옛 구조로 돎                                                | main 에서 `workflow_dispatch`                                                                      |

- **MSRV 검사는 큐에서만 돈다** (PR 단계 skip). `Cargo.lock` 미추적이라 간접 의존성의 rust-version 상향(예: uuid 1.27 → rustc 1.89)이 코드 변경 없이 모든 큐 실행을 깨뜨린다. 진단 = `CARGO_RESOLVER_INCOMPATIBLE_RUST_VERSIONS=fallback cargo +<msrv> generate-lockfile` (PR #224).
- **필수 검사는 ruleset 이 아니라 classic branch protection**(`branches/main/protection/required_status_checks`)에 있다 — CI job 이름을 바꾸면 여기도 PATCH 해야 큐가 멈추지 않는다 (MSRV job 은 버전 없는 `Verify › MSRV`).
- **Release PR 의 CHANGELOG 손 보완은 큐 등록 직전에** — main 이 움직이면 release-plz 가 Release PR 을 닫고 새 브랜치로 다시 만들어 보완 커밋이 버려진다 (#223 → #225).

---

## 9. Python 배포 (PyPI)

Rust 크레이트·npm 과 달리 Python wheel 은 release-plz 가 만들지 않는다. `.github/workflows/pypi-publish.yml` 이 별도로 돌고, 버전은 여전히 release-plz 가 계산한 워크스페이스 버전을 따른다. 아래 절차는 그 워크플로를 사람이 어떻게 부르는지를 적는다.

### 9.1 트리거와 대상

| 이벤트                               | 태그 출처                          | 게시 대상                           |
| ------------------------------------ | ---------------------------------- | ----------------------------------- |
| `release: published` (umbrella `v*`) | `release.tag_name`                 | **PyPI**                            |
| `workflow_dispatch`                  | "Use workflow from" 에서 고른 태그 | 입력 `target` (기본값 **TestPyPI**) |

**게시 대상에 GitHub Release 는 없다.** release-plz 가 만드는 워크스페이스 Release 는 발행 후 에셋을 붙일 수 없는 불변 객체라, wheel·sdist 를 그쪽에 복제하는 잡을 두지 않는다 — 특정 파일이 필요하면 PyPI 의 [files 페이지](https://pypi.org/project/hwpforge/#files)에서 받는다(`pip` 이 보는 것과 같은 바이트·sha256).

**태그를 푸시하는 것만으로는 아무 일도 일어나지 않는다.** `py-v*` push 트리거는 제거했다 — 리허설에 쓸 태그를 origin 에 올려야 "Use workflow from" 목록에 뜨는데, 그 준비 동작이 곧 프로덕션 게시가 되어 버리고(그리고 그 파일명을 영구히 태워 이후 릴리스 업로드를 hash 불일치로 깨뜨리고) 만다. 프로덕션에 닿는 길은 릴리스 이벤트와 명시적 수동 실행 둘뿐이고, 기본값은 TestPyPI 다.

수동 실행에는 태그 입력란이 없다. **Actions → PyPI Publish → Run workflow → "Use workflow from" 에서 `Tags` 를 고르고 태그를 선택**한 뒤 `target` 만 정한다. 브랜치를 고르면 `Resolve › Tag` 가 거부한다. 그 드롭다운에 태그가 보이려면 **그 태그의 트리에 `pypi-publish.yml` 이 있어야** 한다 — 이 워크플로가 main 에 들어가기 전에 찍힌 태그로는 수동 실행을 할 수 없다.

### 9.2 태그 문법

워크스페이스 릴리스 태그는 `vX.Y.Z` 하나뿐이고 Cargo 워크스페이스 버전과 **정확히** 같아야 한다. Python 전용 태그는 네 가지뿐이다.

| 형태                | 예                   | 언제                            |
| ------------------- | -------------------- | ------------------------------- |
| `py-vX.Y.Z`         | `py-v0.16.4`         | 같은 버전을 그대로 다시 게시    |
| `py-vX.Y.Z.postM`   | `py-v0.16.4.post1`   | 같은 소스를 다시 빌드 (M ≥ 1)   |
| `py-vX.Y.Z.N`       | `py-v0.16.4.1`       | Python 층만 고친 릴리스 (N ≥ 1) |
| `py-vX.Y.Z.N.postM` | `py-v0.16.4.1.post2` | 그 릴리스의 재빌드              |

epoch·pre-release·dev·local 세그먼트와 다섯 번째 release 성분은 거부된다. PEP 440 정규화 결과가 `py-v` 를 뗀 문자열과 **글자 그대로** 같아야 하므로 `py-v0.16.04` 도 거부된다. 앞 세 성분은 항상 현재 Cargo 버전이어야 하고, Rust 크레이트 버전은 이 경로에서 절대 바뀌지 않는다. `post` 는 PEP 440 이 "소프트웨어에 영향 없는 정정" 으로 한정하므로 **코드 변경에는 쓰지 않는다** — 코드가 바뀌면 `.N` 이다.

규칙의 소유자는 `.github/scripts/resolve_release_tag.py` 이고, 같은 파일의 `--self-check` 가 수용·거부 표를 계정 없이 재현한다.

```console
uv run --no-project --with packaging python .github/scripts/resolve_release_tag.py --self-check
```

### 9.3 Python 전용 태그를 붙이는 절차

1. 고칠 내용을 main 에 머지한다 (평시 Python 변경은 다음 워크스페이스 릴리스에 그냥 실려 나가므로, 이 절차는 **긴급 수정**용이다).
2. 그 커밋에 태그를 붙여 푸시한다 — `git tag py-v0.16.4.1 <commit>` 후 `git push origin py-v0.16.4.1`. 이 푸시는 아무것도 실행하지 않는다. 태그를 "Use workflow from" 목록에 띄우는 것이 전부다.
3. **Actions → PyPI Publish → Run workflow → "Use workflow from" 에서 그 태그를 고르고 `target: pypi`** 로 실행한다. TestPyPI 로 먼저 한 번 돌려 보고 싶으면 같은 태그에 `target: testpypi` 로 실행한 뒤 다시 `pypi` 로 실행하면 된다 — 두 대상은 서로 다른 environment 와 index 를 쓴다.
4. 워크플로는 **태그 ref 위에서** 돌고 모든 잡이 같은 커밋(`github.sha`)을 체크아웃한다 — 체크아웃할 ref 가 입력에서 오지 않으므로 기본 브랜치와 공유되는 캐시를 오염시킬 경로가 없다. 같은 이유로 이 워크플로에는 캐시 액션이 하나도 없다 (릴리스 빌드는 cold 가 정상이다). 게시 직전에 태그가 여전히 그 커밋을 가리키는지 다시 확인한다. `pyproject.toml` 의 `dynamic = ["version"]` 은 러너의 일회용 체크아웃에서만 정적 버전으로 바뀌고 빌드 뒤 원본이 복원된다 (`git diff --exit-code` 로 증명). 저장소에는 아무것도 커밋되지 않는다.

release-plz 의 `git_tag_name = "v{{ version }}"` 과 접두사가 달라 충돌하지 않는다.

### 9.4 검증된 것과 남은 것

이 절은 게시 경로에서 **무엇이 실제로 확인됐는지**를 적는다. 아래 "릴리스마다 도는 점검표"만 반복 작업이고, 나머지는 기록이다.

**2026-09-18 TestPyPI 리허설에서 실측**(전부 `workflow_dispatch` + `target=testpypi`):

- 네 가지 태그 형태(`py-v0.16.4` · `py-v0.16.4.post1` · `py-v0.16.4.1` · `py-v0.16.4.1.post2`) 각각이 `Resolve › Tag` 를 통과하고 TestPyPI 에 6개 파일(wheel 5 + sdist)을 올렸다. wheel 파일명·`METADATA`·`PKG-INFO` 버전이 태그와 일치.
- 거부되어야 할 태그(`py-v0.16.4.0` 등)와 브랜치 선택은 같은 자리에서 실패했다.
- 새 가상환경에서 wheel 설치·import 성공. sdist 강제 설치가 소스에서 1분 08초에 빌드됐다.
- 같은 run 의 게시 잡 재실행이 6개 전부 `already exists, skipping` 으로 통과.
- 이미 게시된 태그를 **새로 dispatch** 하면 재빌드된 바이트가 달라 `--check-url` 이 거부한다(exit 2) — `Local file and index file do not match for hwpforge-…-macosx_10_12_x86_64.whl`. 고장이 아니라 **안전 속성**이다: 이미 올라간 파일을 덮어쓰지 않는다. 멱등성은 오직 이 검사에서 온다(PyPI 는 파일명 재사용을 영구히 거부한다).

**프로덕션 첫 업로드**: `0.16.5` 에서 PyPI `hwpforge` 에 wheel 5 + sdist 가 올라갔다.

**아직 실측하지 않은 것**: 토큰으로 진짜 3/6 부분 게시 상태를 만든 뒤의 복구. 절차는 — 아티팩트를 내려받아 `uv publish --trusted-publishing never --publish-url https://test.pypi.org/legacy/ --check-url https://test.pypi.org/simple/ <파일 3개>` 로 셋만 올리고(토큰 사용), 그다음 **Actions → 그 run → "Re-run failed jobs"** 로 `Publish › TestPyPI` 만 다시 돌려 로그에 **skip 3 · upload 3** 이 찍히는지 본다. 아티팩트 보관은 14일이므로 그 안에 해야 한다. 새로 dispatch 해서는 안 된다(위 `--check-url` 거부).

#### 릴리스마다 도는 점검표

- [ ] 레지스트리 실측 — `curl -s https://pypi.org/pypi/hwpforge/json | jq '.info.version, (.urls[].filename)'` 로 버전과 파일 6개(wheel 5 + sdist)를 확인한다. TestPyPI 는 같은 명령의 `https://test.pypi.org/pypi/hwpforge/json`.
- [ ] 설치 확인 (wheel 경로) — 새 환경에서 설치하고 import 한다:

```console
uv venv /tmp/hf-check
uv pip install --python /tmp/hf-check/bin/python --index-url https://pypi.org/simple/ "hwpforge==<ver>"
uv run --python /tmp/hf-check/bin/python python -c "import hwpforge, sys; print(hwpforge.__version__, sys.platform)"
```

- [ ] sdist 가 실제로 컴파일되는지 — wheel 이 있으면 설치 해석기가 그것을 고르므로 명시적으로 막아야 한다 (Rust 1.92 + maturin 필요):

```console
uv venv /tmp/hf-sdist
uv pip install --python /tmp/hf-sdist/bin/python --no-binary hwpforge \
  --index-url https://pypi.org/simple/ "hwpforge==<ver>"
```

TestPyPI 에 올린 것을 같은 방법으로 확인할 때는 인덱스를 둘 다 봐야 한다 — 빌드 의존성(maturin)은 **PyPI** 에서 와야 하는데 TestPyPI 에는 maturin 0.7.9 뿐이라, `--index-url` 을 TestPyPI 로만 두면 소스 빌드가 깨진다. 그래서 기본 인덱스는 PyPI 로 두고 `--extra-index-url https://test.pypi.org/simple/ --index-strategy unsafe-best-match` 를 더한다. wheel 경로는 의존성이 없으므로 `--index-url` 하나면 충분하다.

### 9.5 Release PR 과 Python 배포의 관계

**Release PR 을 막는 Python 쪽 조건은 없다.** `pypi-publish.yml` 은 main 에 있고, §9.6 선행 작업도 끝나 있으며, 첫 wheel 은 `0.16.5` 에서 나갔다. 평소처럼 §8 의 머지 큐 규칙만 지키면 된다.

지켜야 할 제약은 하나 남는다: **`release: published` 이벤트는 재생할 수 없다.** 어떤 릴리스에서 PyPI 게시가 실패하면 그 이벤트를 다시 발생시킬 수 없으므로 손으로 복구해야 하는데, 복구법은 **얼마나 올라갔는지에 따라 갈린다**:

- **하나도 안 올라갔으면** — §9.1 의 `workflow_dispatch` 로 그 태그를 골라 `target: pypi` 로 돌린다.
- **일부만 올라갔으면** — 새로 dispatch 하면 안 된다. 재빌드한 바이트가 달라 `--check-url` 이 이미 올라간 파일에서 거부한다(§9.4). **Actions → 그 파일들을 만든 run → 게시 잡만 재실행** 해야 한다. 아티팩트 보관은 14일이므로 그 안에 해야 하고, 지났으면 남은 파일을 `.N` 버전으로 다시 내보내는 수밖에 없다(PyPI 는 파일명 재사용을 영구히 거부한다).

### 9.6 사용자(관리자) 선행 작업

워크플로는 이 표가 채워지기 전에는 **조용히 건너뛰지 않고 실패한다** — `--trusted-publishing always` 는 토큰으로 되돌아가지 않고 그 자리에서 죽는다. 바꿔 말해 게시가 성공했다는 것 자체가 그 대상의 표가 채워졌다는 증거다: TestPyPI 는 2026-09-18 리허설이, PyPI 는 `0.16.5` 업로드가 그렇게 증명했다. 아래는 계정을 새로 만들거나 조직이 바뀔 때 다시 보는 표다.

| 무엇                          | 값                                                                                                       |
| ----------------------------- | -------------------------------------------------------------------------------------------------------- |
| PyPI 계정 + 2FA               | 이름 `hwpforge` 는 예약되지 않는다 — pending publisher 는 선점 장치가 아니므로 첫 업로드를 미루지 않는다 |
| TestPyPI 계정 + 2FA           | 리허설용, 별도 계정                                                                                      |
| PyPI pending publisher        | owner `ai-screams` · repository `HwpForge` · workflow `pypi-publish.yml` · environment `pypi`            |
| TestPyPI pending publisher    | 같은 값에 environment `testpypi`                                                                         |
| GitHub environment `pypi`     | 같은 이름으로 생성. 필요하면 reviewer 를 붙여 수동 승인 게이트로 쓴다                                    |
| GitHub environment `testpypi` | 같은 이름으로 생성, reviewer 없이                                                                        |

증빙은 `gh api repos/ai-screams/HwpForge/environments` 출력을 PR 기록에 남긴다. 토큰은 쓰지 않는다 — OIDC 뿐이다.

### 9.7 이용자에게 알릴 것

정확 핀(`==X.Y.Z`)을 쓰는 이용자는 `py-vX.Y.Z.N` 로 나가는 Python 전용 수정을 받지 못한다. 문서와 안내에서는 `\~=X.Y.Z` 를 권한다.
