# rapps

USB로 연결한 Android 폰에 설치된 앱(패키지) 목록을 보여주는 Windows·macOS 프로그램. 화면은 [rhex](https://github.com/helord/rhex)의 테마를 씁니다.

- 폰 연결·해제·USB 디버깅 허용을 실시간으로 표시
- 앱의 아이콘과 이름 표시. APK에서 필요한 부분만 읽어 와 `data/icons`에 보관하며, 읽지 못하면 패키지 이름만 표시
- 전체 / 설치한 앱 / 시스템 필터, 앱 이름과 패키지 이름 검색(시스템 앱의 이름은 목록에 한 번 보인 뒤부터 검색됨)
- 열 제목의 경계선을 끌어 너비 조절, 경계선을 더블클릭하면 내용에 맞춤. 너비는 저장되며, 열 제목을 오른쪽 클릭하면 자동 너비로 되돌릴 수 있음
- 긴 내용은 가로 스크롤(아래 스크롤바 또는 Shift+휠). 패키지 열은 왼쪽에 고정
- 자동 너비는 지금 보이는 앱에 맞춤
- 오른쪽 클릭 메뉴로 패키지 이름과 APK 위치 복사
- 앱을 더블클릭하면 작업창 열기(Esc로 돌아가기)
  - 앱이 입체 블록으로 보이고, 선택한 작업 폴더에 풀린 만큼 코드·리소스·설정 층으로 벌어짐. 멈춰 있을 때는 다시 그리지 않으며, 느린 PC에서는 자동으로 간단해짐. 설정에서 끌 수 있음
  - 아래쪽 **작업 폴더** 목록에서 컴파일할 폴더를 클릭해 선택, 더블클릭하면 폴더 열기. 작업 중에는 선택을 바꿀 수 없음
  - **디컴파일**: 새 작업 폴더에 코드(smali)와 리소스를 풀고 jadx-gui로 열기. split APK는 하나로 합침
  - **디컴파일 (-r)**: 리소스는 원본 그대로 두고 코드만 푼 뒤 폴더 열기. 코드만 고칠 때 알맞음
  - **컴파일**: 작업 폴더의 `src`를 APK로 묶고 서명해 `폴더이름-mod.apk`로 저장
  - **컴파일 후 설치**: 묶어서 바로 설치. 원래 앱은 서명이 달라 처음 한 번은 삭제해야 하며, 삭제하기 전에 물어봄
  - **APK 설치**: PC의 APK 설치 또는 덮어쓰기. split APK는 모두 함께 선택
  - **삭제**: 앱과 데이터 삭제. 시스템 앱은 현재 사용자에게서만 제거
  - **APK 추출**: 누르면 두 가지 중에서 선택
    - **원본 추출**: 폰에 있는 APK(split 포함)를 고른 폴더 안의 새 폴더에 그대로 저장. 서명 유지
    - **단일 APK 추출**: split APK를 하나로 합쳐 저장. 서명이 바뀌므로 분석용. 원래 APK가 하나인 앱은 원본 그대로 저장
  - **데이터 폴더 콘솔**: 앱의 데이터 폴더에서 `adb shell` 열기. root 권한이 있거나 디버그용 앱이어야 함. 현재 사용자가 0번이면 `/data/data`, 아니면 `/data/user/번호` 아래 폴더
  - **APK 폴더 콘솔**: APK가 있는 폴더(`/data/app` 등)에서 `adb shell` 열기
- APK 파일만 있을 때는 창에 끌어다 놓거나 위쪽의 파일 열기 버튼으로 고르면 같은 작업창이 열림. 폰 없이도 디컴파일과 컴파일 가능
  - APK 하나, 나뉜 APK 여러 개(`base.apk` 포함), 여러 APK를 묶은 `.apks`·`.xapk`·`.apkm`을 받음. OBB 같은 추가 데이터는 설치하지 않음
  - 받은 파일은 고치지 않으며, 디컴파일할 때 작업 폴더의 `original`로 복사해 사용
  - **APK 설치**는 그 파일을 그대로 설치하고, 끝나면 폰에 설치된 앱의 작업창으로 이동할지 물어봄. **jadx로 보기**는 디컴파일 없이 열기. 폰은 설치할 때만 필요
  - 폰에 같은 앱이 있으면 "폰에 설치됨"으로 표시하며, 누르면 폰의 앱 작업창으로 이동. 작업 폴더 목록은 함께 쓰고, 파일에서 만들었는지 폰에서 만들었는지 표시
  - 폰에 서명이 다른 앱이 있으면 삭제하고 설치할지 물어봄
- rapps로 서명한 앱(수정했거나 합친 앱)은 작업창에 "rapps로 서명됨"으로 표시. 폰에 있는 그런 앱을 디컴파일할 때는 원본이 아니라고 먼저 알림
- 버전이 같아도 APK의 내용(SHA-256)이 다르면 다른 앱으로 보고 새 작업 폴더를 만듦

## macOS에서 다른 점

- 설정, 서명 키, 작업 폴더, 임시 파일은 `~/Library/Application Support/rapps`에 저장합니다. 앱 묶음(`rapps.app`) 안에는 쓰지 않습니다. 모두 지우려면 앱과 이 폴더를 함께 지우세요. 작업 폴더 위치는 설정에서 바꿀 수 있습니다.
- 새 버전은 `rapps.app`만 바꾸면 됩니다. 작업물과 서명 키는 그대로 남습니다.
- 글꼴은 macOS에 있는 San Francisco와 Apple SD 산돌고딕 Neo를 씁니다. 앱에 넣어 배포하지는 않으며, 없으면 Pretendard를 씁니다. 앱 이름과 큰 버튼 같은 굵은 글자는 Windows와 같이 Pretendard Medium입니다.
- 단축키: 검색 Cmd+F, 새로 고침 Cmd+R(또는 F5)
- 콘솔은 `.command` 파일을 여는 기본 터미널에서 열립니다.
- jadx는 `brew install jadx`로 설치하면 자동으로 찾습니다. 없으면 이 명령을 안내합니다. 직접 지정할 때는 `bin` 폴더의 `jadx-gui` 파일을 고릅니다. 앱에 든 줄인 Java로는 jadx를 실행하지 않으므로 Java가 따로 있어야 합니다.
- adb와 Java는 Homebrew, `~/Library/Android/sdk`, Android Studio에서도 찾습니다.
- 개발자 인증서로 서명하지 않았습니다. 다른 Mac에서 내려받아 처음 열 때 막히면 시스템 설정 → 개인정보 보호 및 보안에서 "그래도 열기"를 누르세요.

## 준비

- adb: 배포판에는 `platform-tools` 폴더로 들어 있습니다. PATH, Android SDK, 프로그램 옆 순으로 찾으므로 PC에 이미 adb가 있으면 그것을 씁니다. rapps가 켠 adb와 프로그램 폴더 안의 adb는 rapps를 닫을 때 함께 끕니다. 무선(`adb connect`)으로 연결한 기기는 그때 연결이 끊깁니다.
- Java: 단일 APK 추출, 디컴파일, 컴파일에 필요하며 배포판에는 `jre` 폴더로 들어 있습니다. 프로그램 옆 `jre` 폴더, `JAVA_HOME`, PATH, Android Studio 순으로 찾습니다.
- jadx: 디컴파일한 코드를 볼 때만 필요하며 배포판에 들어 있지 않습니다. 프로그램 옆 `jadx` 폴더, PATH, winget 설치 폴더에서 `jadx-gui`를 찾고, 없으면 설정(톱니바퀴)에서 파일을 지정합니다.
- 폰: 개발자 옵션 → USB 디버깅 켜기

## 빌드

```
cargo build --release
```

결과: `target\release\rapps.exe`

배포용 묶음(프로그램 + adb + 줄인 Java)은 JDK와 Android platform-tools가 있는 PC에서 만듭니다. 결과는 `dist` 폴더에 생깁니다.

```
powershell -ExecutionPolicy Bypass -File bundle.ps1
```

Mac에서는 `cargo build --release`로 `target/release/rapps`가 생기고, 배포용 앱은 다음 명령으로 만듭니다. 결과는 `dist/rapps.app`과 zip이며, 만든 Mac과 같은 종류의 CPU에서 실행됩니다.

```
./bundle.sh
```

`--no-java`를 붙이면 Java를 빼고 만듭니다.

PR을 올리면 GitHub Actions가 Windows와 Mac에서 테스트하고 묶음을 만듭니다. 새 버전은 `Cargo.toml`의 버전과 `.github/release-notes.md`를 고쳐 `main`에 올린 뒤 `v0.2.0`처럼 태그를 푸시하고, Windows와 Mac에서 각각 만든 zip을 GitHub 릴리스에 직접 올립니다.

목록은 폰의 현재 사용자 기준이며 보안 폴더와 업무 프로필의 앱은 나오지 않습니다.

합친 APK는 처음 추출할 때 만들어 `data` 폴더에 보관하는 키로 서명합니다(APK Signature Scheme v2, Android 7 이상).

## 저장 위치와 삭제

rapps가 만드는 파일은 모두 rapps 폴더 안에 있습니다. **rapps를 닫고 폴더를 지우면 전부 없어집니다.** 수정한 앱과 서명 키도 함께 지워지므로 필요하면 먼저 복사해 두세요.

- `data`: 설정, 서명 키, 앱 이름과 아이콘, rapps에서 연 jadx의 캐시(설정에서 비울 수 있음)
- `work`: 디컴파일한 앱
- `temp`: 작업 중에만 쓰는 임시 파일. 강제로 종료돼 남은 것은 하루가 지난 뒤 다시 켤 때 지움

추출할 때 직접 고른 저장 위치와 설정에서 바꾼 작업 폴더 위치는 그대로 남습니다. adb가 폰 인증에 쓰는 `%USERPROFILE%\.android`와 jadx 자체 설정은 다른 프로그램과 함께 쓰는 것이라 rapps가 지우지 않습니다.

새 버전으로 바꿀 때는 기존 폴더를 지우지 말고 새 zip의 내용을 **그 위에 덮어쓰면** 작업물과 서명 키가 유지됩니다. 이전 버전이 다른 곳에 저장한 설정, 서명 키, 작업 폴더는 처음 실행할 때 옮겨 옵니다.

## 작업 폴더

디컴파일하면 rapps 폴더 안에 `work\패키지-버전` 폴더가 생깁니다. 위치는 설정(톱니바퀴)에서 바꿀 수 있습니다. 다시 디컴파일해도 기존 폴더는 덮어쓰지 않습니다.

- `src`: 고칠 파일. 코드는 `smali`, 리소스는 `resources`(-r이면 `resources.arsc` 그대로)
  - 이름의 대소문자만 다른 파일(`res/x6.xml`과 `res/X6.xml`)은 Windows와 Mac에서 한 폴더에 둘 수 없어 다른 이름으로 저장합니다(Windows는 `alias_7ccb4485`, Mac은 `X6-case1.xml`처럼). 원래 이름은 `path-map.json`에 있으며 컴파일할 때 되돌립니다. Mac에서는 리소스 이름 자체가 대소문자만 다른 앱을 `-r`로만 다시 컴파일할 수 있으며, 그때는 알려 줍니다.
  - Mac의 Finder가 폴더에 남기는 `.DS_Store`는 컴파일할 때 지웁니다. 원본 APK에 있던 것은 그대로 둡니다.
- `original`: 폰에 있던 APK, 또는 받은 APK 파일의 사본
- `project.txt`: 앱과 버전, 어디에서 만들었는지, APK의 SHA-256
- `merged.apk`: split APK를 합친 것(split 앱만)
- `폴더이름-mod.apk`: 컴파일한 결과

## 다른 PC에서 이어서 개발하기

1. 설치할 것
   - [Rust](https://rustup.rs) 1.95 이상(MSVC)과 Visual Studio Build Tools의 "C++를 사용한 데스크톱 개발"
   - `bundle.ps1`로 배포판을 만들 때만: JDK 25(Temurin에서 확인)와 Android platform-tools
   - Mac: Rust와 Xcode Command Line Tools(`xcode-select --install`). `bundle.sh`에는 JDK(`brew install openjdk`, Android Studio에 든 Java로는 안 됨)와 Android platform-tools
2. 이 저장소를 받아 `cargo run`으로 실행, `cargo test`로 테스트. APKEditor는 `assets`에 들어 있어 따로 받지 않아도 됩니다.
3. `target`과 `dist`는 저장소에 없습니다. 각각 `cargo build --release`와 `bundle.ps1`(Mac은 `bundle.sh`)로 다시 만듭니다.

저장소에 없는 개인 파일은 실행 파일 옆 `data` 폴더에 있습니다. 없어도 새로 만들어집니다. `cargo run`으로 실행하면 `target` 안에 생기므로 `cargo clean`으로 함께 지워집니다.

- `columns.txt`: 열 너비
- `jadx.txt`: 설정에서 지정한 jadx-gui 위치
- `projects.txt`: 설정에서 지정한 작업 폴더 위치
- `signing-key.der`, `signing-cert.der`: 합친 APK의 서명 키. 새 PC에서 추출한 단일 APK를 예전 PC에서 추출한 것 위에 덮어 설치하려면 두 파일을 함께 옮겨야 합니다. 하나만 있거나 서로 맞지 않으면 기존 키를 덮어쓰지 않고 오류로 알립니다. 저장소에는 올리지 마세요.

실제 폰으로 추출을 시험하려면(PowerShell):

```
$env:RAPPS_SERIAL = "adb devices에 나온 시리얼"
$env:RAPPS_PACKAGE = "패키지 이름"
$env:RAPPS_OUT = "결과를 저장할 폴더"
cargo test phone -- --ignored --nocapture
```

설치와 삭제까지 시험하려면 `RAPPS_APKS`에 APK 파일을 `;`로 이어 적고 `cargo test round_trip -- --ignored --nocapture`를 실행합니다. 그 앱을 설치했다가 지우므로, 이미 설치된 앱이면 시작하지 않습니다. 폰에서 가져온 것과 파일로 준 것의 디컴파일 결과가 같은지는 `the_same_from_the_phone_and_from_files`(`RAPPS_SERIAL`, `RAPPS_PACKAGE`)로 비교합니다. 이름과 아이콘 읽기는 `every_icon`(모든 앱)과 `split_app`(split APK)으로 시험하며, 필요한 값은 `src/art.rs`의 설명에 있습니다. `RAPPS_EDIT`에 `원래글자=바꿀글자`를 적으면 디컴파일한 파일을 고친 뒤 컴파일합니다.

| 파일 | 내용 |
|---|---|
| `src/adb.rs` | adb 서버와 통신: 기기 추적, 앱 목록, 파일 복사 |
| `src/app.rs` | 창의 상태와 화면 배치, 종료 |
| `src/app/list.rs` | 기기와 앱 목록, 상태 표시줄 |
| `src/app/workspace.rs` | 작업창 |
| `src/app/dialogs.rs` | 설정, 질문, 결과 창 |
| `src/app/jobs.rs` | 파일 열기, 추출, 디컴파일, 컴파일, 설치 시작 |
| `src/app/tests.rs` | 화면 테스트 |
| `src/export.rs` | APK 추출과 병합(APKEditor 실행) |
| `src/file.rs` | 받은 APK 파일 읽기: 앱 정보, 묶음 풀기, 내용 비교 |
| `src/project.rs` | 작업 폴더: 디컴파일과 컴파일(APKEditor 실행) |
| `src/case.rs` | 대소문자만 다른 파일 이름 구분 |
| `src/work.rs` | 작업창 기능: 설치, 삭제, 콘솔, jadx 열기 |
| `src/sign.rs` | APK 서명(v2) |
| `src/settings.rs` | 열 너비, jadx와 작업 폴더 위치 저장 |
| `src/os/windows.rs`, `src/os/macos.rs` | OS마다 다른 부분: 콘솔, 폴더 열기, 프로세스, 찾는 위치 |
| `src/art.rs` | 앱의 이름과 아이콘: 폰에서 읽기, 그리기, 보관 |
| `src/res.rs` | APK의 리소스 표와 바이너리 XML 읽기 |
| `src/stage.rs`, `src/stage.wgsl`, `src/blit.wgsl` | 작업창의 입체 블록: 그래픽 카드로 그리기, 부담 조절 |
| `src/icons.rs` | 화면 아이콘 |
| `src/theme.rs` | rhex에서 가져온 테마 |

## 포함된 프로그램

[APKEditor](https://github.com/REAndroid/APKEditor) 1.4.9 (Apache License 2.0)가 실행 파일에 들어 있습니다. 배포할 때는 [라이선스](assets/APKEditor-LICENSE.txt)를 함께 넣어 주세요. Windows에서는 smali 파일의 이름을 더 빨리 정하도록 고친 클래스 세 개를 함께 씁니다. 무엇을 고쳤는지는 [assets/names](assets/names)에 있으며, 원본 jar는 그대로입니다. APKEditor를 올리면 `assets/names/make.py`를 다시 실행하세요.

화면 글꼴 [Pretendard](https://github.com/orioncactus/pretendard) 1.3.9 (SIL Open Font License 1.1)도 실행 파일에 들어 있습니다. 마찬가지로 [라이선스](assets/Pretendard-LICENSE.txt)를 함께 넣어 주세요.

Mac용에는 아이콘 글꼴 [Phosphor](https://github.com/phosphor-icons/core)도 [egui-phosphor](https://github.com/amPerl/egui-phosphor)를 통해 들어 있습니다(MIT, [라이선스](assets/Phosphor-LICENSE.txt)).

배포판의 `jre` 폴더는 OpenJDK(GPLv2 + Classpath Exception)에서 필요한 모듈만 뽑은 것이며, 라이선스는 `jre\legal`에 있습니다.

`platform-tools` 폴더의 adb는 Android 오픈소스 프로젝트의 프로그램(Apache License 2.0)이며, 고지 사항은 그 안의 `NOTICE.txt`에 있습니다.
