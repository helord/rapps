# rapps

Android 앱을 추출하고, 디컴파일해 고친 뒤, 다시 컴파일해 설치하는 Windows·macOS 프로그램. 연결한 폰의 앱이나 APK 파일로 작업합니다.

- 폰에 설치된 앱을 아이콘, 이름과 함께 보여주고 검색
- APK 추출: 원본 그대로, 또는 split APK를 하나로 합쳐서
- 디컴파일한 코드(smali)와 리소스를 고친 뒤 컴파일, 서명, 설치까지 한 창에서
- 폰 없이 APK 파일만으로도 디컴파일과 컴파일

[내려받기](#내려받기) · [준비](#준비) · [사용법](#사용법) · [작업 폴더](#작업-폴더) · [저장 위치, 업데이트, 삭제](#저장-위치-업데이트-삭제) · [macOS에서 다른 점](#macos에서-다른-점) · [개발](#개발) · [포함된 프로그램](#포함된-프로그램)

## 내려받기

[최신 릴리스](https://github.com/helord/rapps/releases/latest)의 Assets에서 받으세요.

| 컴퓨터 | 파일 | 시작 |
|---|---|---|
| Windows (x64) | `rapps-버전-windows-x64.zip` | 압축을 풀고 `rapps` 폴더의 `rapps.exe` 실행 |
| Mac (Apple Silicon, M1 이후), macOS 11 이상 | `rapps-버전-macos-arm64.zip` | 압축을 풀고 `rapps.app`을 응용 프로그램 폴더로 옮긴 뒤 실행 |

Mac에서 처음 열면 경고 창이 나옵니다. 휴지통으로 보내지 말고 **완료**를 누른 뒤, 시스템 설정 → 개인정보 보호 및 보안에서 **그래도 열기**를 누르세요. 개발자 인증서로 서명하지 않아서 나오는 안내입니다.

## 준비

- **폰**: 개발자 옵션에서 USB 디버깅을 켜고 USB로 연결한 뒤, 폰에 뜨는 창에서 허용합니다. APK 파일로만 작업하면 폰은 설치할 때만 필요합니다.
- **jadx**: 디컴파일한 코드를 볼 때만 필요하며 배포판에 들어 있지 않습니다. Mac에서는 `brew install jadx`로 설치합니다. 자동으로 찾지 못하면 설정(톱니바퀴)에서 `jadx-gui` 파일을 지정하세요.
- **adb와 Java**: 배포판에 들어 있어 따로 설치하지 않아도 됩니다.

<details>
<summary>프로그램을 찾는 순서</summary>

- adb: PATH, Android SDK, 프로그램 옆 `platform-tools` 폴더 순. PC에 이미 adb가 있으면 그것을 씁니다. rapps가 켠 adb와 프로그램 폴더 안의 adb는 rapps를 닫을 때 함께 끄며, 무선(`adb connect`)으로 연결한 기기는 그때 연결이 끊깁니다.
- Java: 프로그램 옆 `jre` 폴더, `JAVA_HOME`, PATH, Android Studio 순. 단일 APK 추출, 디컴파일, 컴파일에 씁니다.
- jadx: 설정에서 지정한 파일, 프로그램 옆 `jadx` 폴더, PATH, winget 설치 폴더에서 찾습니다.

Mac에서 더 찾아보는 곳은 [macOS에서 다른 점](#macos에서-다른-점)에 있습니다.

</details>

## 사용법

### 앱 목록

- 폰을 연결하면 앱 목록이 나옵니다. 연결, 해제, USB 디버깅 허용이 바로 반영됩니다.
- 전체 / 설치한 앱 / 시스템으로 거르고, 앱 이름이나 패키지 이름으로 검색합니다. 시스템 앱의 이름은 목록에 한 번 보인 뒤부터 검색됩니다.
- 앱을 더블클릭하면 작업창이 열리고, Esc로 돌아옵니다.
- 오른쪽 클릭 메뉴에서 패키지 이름과 APK 위치를 복사합니다.
- 열 너비는 제목의 경계선을 끌어 바꾸고, 더블클릭하면 내용에 맞춥니다. 열 제목을 오른쪽 클릭하면 자동 너비로 되돌립니다. 긴 내용은 아래 스크롤바나 Shift+휠로 봅니다.
- 목록은 폰의 현재 사용자 기준이며 보안 폴더와 업무 프로필의 앱은 나오지 않습니다. 아이콘과 이름을 읽지 못한 앱은 패키지 이름만 나옵니다.

### 앱 고치기

1. 작업창에서 **디컴파일**을 누르면 새 작업 폴더가 생깁니다.
2. 작업 폴더의 `src`에서 코드나 리소스를 고칩니다.
3. 아래쪽 **작업 폴더** 목록에서 그 폴더를 선택하고 **컴파일 후 설치**를 누릅니다.

고친 앱은 원래 앱과 서명이 달라, 처음 한 번은 원래 앱을 삭제해야 설치됩니다. **삭제하면 앱 데이터도 사라지므로** 먼저 물어봅니다.

### 작업창의 기능

| 버튼 | 하는 일 |
|---|---|
| 디컴파일 | 코드(smali)와 리소스를 풀고 jadx-gui로 열기. split APK는 하나로 합침 |
| 디컴파일 (-r) | 리소스는 원본 그대로 두고 코드만 푼 뒤 폴더 열기. 코드만 고칠 때 알맞음 |
| 컴파일 | 선택한 작업 폴더의 `src`를 APK로 묶고 서명해 `폴더이름-mod.apk`로 저장 |
| 컴파일 후 설치 | 묶어서 바로 설치 |
| APK 설치 | PC의 APK를 설치하거나 덮어쓰기. split APK는 모두 함께 선택 |
| APK 추출 → 원본 추출 | 폰에 있는 APK(split 포함)를 고른 폴더 안의 새 폴더에 그대로 저장. 서명 유지 |
| APK 추출 → 단일 APK 추출 | split APK를 하나로 합쳐 저장. 서명이 바뀌므로 분석용. 원래 APK가 하나인 앱은 원본 그대로 저장 |
| 데이터 폴더 콘솔 | 앱의 데이터 폴더(`/data/data` 등)에서 `adb shell` 열기. root 권한이 있거나 디버그용 앱이어야 함 |
| APK 폴더 콘솔 | APK가 있는 폴더(`/data/app` 등)에서 `adb shell` 열기 |
| 삭제 | 앱과 데이터 삭제. 시스템 앱은 현재 사용자에게서만 제거 |

- 작업 폴더 목록에서 클릭하면 컴파일할 폴더로 선택되고, 더블클릭하면 폴더가 열립니다. 작업 중에는 선택을 바꿀 수 없습니다.
- rapps로 서명한 앱(고쳤거나 합친 앱)은 "rapps로 서명됨"으로 표시합니다. 폰에 있는 그런 앱을 디컴파일할 때는 원본이 아니라고 먼저 알립니다.
- 앱은 입체 블록으로 보이며, 선택한 작업 폴더에 풀린 만큼 코드, 리소스, 설정 층으로 벌어집니다. 느린 PC에서는 자동으로 간단해지고, 설정에서 끌 수 있습니다.

### APK 파일로 작업하기

APK 파일을 창에 끌어다 놓거나 위쪽의 파일 열기 버튼으로 고르면 같은 작업창이 열립니다.

- APK 하나, 나뉜 APK 여러 개(`base.apk` 포함), 여러 APK를 묶은 `.apks`, `.xapk`, `.apkm`을 받습니다. OBB 같은 추가 데이터는 설치하지 않습니다.
- 받은 파일은 고치지 않습니다. 디컴파일할 때 작업 폴더의 `original`로 복사해 씁니다.
- **jadx로 보기**는 디컴파일하지 않고 바로 엽니다.
- **APK 설치**는 그 파일을 그대로 설치하고, 끝나면 폰에 설치된 앱의 작업창으로 이동할지 물어봅니다. 폰에 서명이 다른 같은 앱이 있으면 삭제하고 설치할지 먼저 물어봅니다.
- 폰에 같은 앱이 있으면 "폰에 설치됨"으로 표시하며, 누르면 그 앱의 작업창으로 갑니다. 작업 폴더 목록은 함께 쓰고, 파일과 폰 중 어디에서 만들었는지 표시합니다.

## 작업 폴더

디컴파일하면 rapps 폴더 안에 `work\패키지-버전` 폴더가 생깁니다. 위치는 설정(톱니바퀴)에서 바꿀 수 있습니다. 다시 디컴파일해도 기존 폴더는 덮어쓰지 않으며, 버전이 같아도 APK의 내용(SHA-256)이 다르면 다른 앱으로 보고 새 폴더를 만듭니다.

| 이름 | 내용 |
|---|---|
| `src` | 고칠 파일. 코드는 `smali`, 리소스는 `resources`(-r이면 `resources.arsc` 그대로) |
| `original` | 폰에 있던 APK, 또는 받은 APK 파일의 사본 |
| `merged.apk` | split APK를 합친 것(split 앱만) |
| `폴더이름-mod.apk` | 컴파일한 결과 |
| `project.txt` | 앱과 버전, 어디에서 만들었는지, APK의 SHA-256 |
| `.rapps-dex` | 지난번에 컴파일한 코드. 지워도 되며, 지우면 다음 컴파일이 느려질 뿐입니다 |

다시 컴파일할 때는 코드 폴더(`classes`, `classes2` 등)마다 내용 전체를 지난번과 비교해, 달라진 폴더만 컴파일하고 나머지는 `.rapps-dex`의 것을 씁니다. 결과는 전부 컴파일한 것과 같습니다.

이름의 대소문자만 다른 파일(`res/x6.xml`과 `res/X6.xml`)은 Windows와 Mac에서 한 폴더에 둘 수 없어 다른 이름으로 저장합니다(Windows는 `alias_7ccb4485`, Mac은 `X6-case1.xml`처럼). 원래 이름은 `path-map.json`에 있으며 컴파일할 때 되돌립니다.

## 저장 위치, 업데이트, 삭제

Windows에서 rapps가 만드는 파일은 모두 rapps 폴더 안에 있습니다. Mac은 [아래](#macos에서-다른-점)를 보세요.

| 폴더 | 내용 |
|---|---|
| `data` | 설정, 서명 키, 앱 이름과 아이콘, rapps에서 연 jadx의 캐시(설정에서 비울 수 있음) |
| `work` | 디컴파일한 앱 |
| `temp` | 작업 중에만 쓰는 임시 파일. 강제로 종료돼 남은 것은 하루가 지난 뒤 다시 켤 때 지움 |

**업데이트**: rapps를 닫고 새 zip의 내용을 기존 폴더 **위에 덮어쓰세요**. 기존 폴더를 먼저 지우면 작업물과 서명 키가 사라집니다. 아주 예전 버전이 다른 곳에 저장한 설정, 서명 키, 작업 폴더는 처음 실행할 때 옮겨 옵니다.

**삭제**: rapps를 닫고 폴더를 지우면 전부 없어집니다. 고친 앱과 서명 키도 함께 지워지므로 필요하면 먼저 복사해 두세요.

추출할 때 직접 고른 저장 위치와 설정에서 바꾼 작업 폴더 위치는 그대로 남습니다. adb가 폰 인증에 쓰는 `%USERPROFILE%\.android`와 jadx 자체 설정은 다른 프로그램과 함께 쓰는 것이라 rapps가 지우지 않습니다.

### 서명 키

합치거나 컴파일한 APK는 처음 필요할 때 만들어 `data` 폴더에 보관하는 키로 서명합니다(APK Signature Scheme v2, Android 7 이상). PC마다 키가 다르므로, 예전 PC에서 만든 앱 위에 새 PC에서 만든 것을 덮어 설치하려면 `signing-key.der`와 `signing-cert.der`를 함께 옮겨야 합니다. 하나만 있거나 서로 맞지 않으면 기존 키를 덮어쓰지 않고 오류로 알립니다. **이 두 파일은 다른 사람에게 주거나 저장소에 올리지 마세요.**

## macOS에서 다른 점

- 설정, 서명 키, 작업 폴더, 임시 파일은 `~/Library/Application Support/rapps`에 저장합니다. `rapps.app` 안에는 쓰지 않습니다. 작업 폴더 위치는 설정에서 바꿀 수 있습니다.
- 업데이트할 때는 rapps를 닫고 `rapps.app`만 바꾸면 됩니다. 모두 지우려면 앱과 위 폴더를 함께 지우세요.
- 단축키: 검색 Cmd+F, 새로 고침 Cmd+R(또는 F5)
- 콘솔은 `.command` 파일을 여는 기본 터미널에서 열립니다.
- jadx를 직접 지정할 때는 `bin` 폴더의 `jadx-gui` 파일을 고릅니다. 앱에 든 줄인 Java로는 jadx를 실행하지 않으므로 Java가 따로 있어야 합니다.
- adb와 Java는 Homebrew, `~/Library/Android/sdk`, Android Studio에서도 찾습니다.
- 리소스 이름 자체가 대소문자만 다른 앱은 `-r`로만 다시 컴파일할 수 있으며, 그때는 알려 줍니다.
- Finder가 폴더에 남기는 `.DS_Store`는 컴파일할 때 지웁니다. 원본 APK에 있던 것은 그대로 둡니다.
- 글꼴은 macOS에 있는 San Francisco와 Apple SD 산돌고딕 Neo를 쓰고, 없으면 Pretendard를 씁니다. 앱 이름과 큰 버튼 같은 굵은 글자는 Windows와 같이 Pretendard Medium입니다.

## 개발

### 필요한 것

| | 빌드와 테스트 | 배포판까지 만들 때 추가로 |
|---|---|---|
| Windows | [Rust](https://rustup.rs) 1.95 이상(MSVC), Visual Studio Build Tools의 "C++를 사용한 데스크톱 개발" | JDK 25(Temurin에서 확인), Android platform-tools |
| Mac | Rust 1.95 이상, Xcode Command Line Tools(`xcode-select --install`) | JDK(`brew install openjdk`. Android Studio에 든 Java로는 안 됨), Android platform-tools |

APKEditor는 `assets`에 들어 있어 따로 받지 않아도 됩니다.

### 빌드와 테스트

```
cargo run
cargo test
cargo build --release
```

실행 파일은 `target` 폴더의 `release`에 생깁니다. `cargo run`으로 실행하면 `data`와 `work`도 `target` 안에 생기므로 `cargo clean`으로 함께 지워집니다.

### 배포판 만들기

프로그램, adb, 줄인 Java를 묶어 `dist` 폴더에 만듭니다.

Windows: `dist\rapps` 폴더와 zip. 그 폴더에 있던 `data`와 `work`는 그대로 둡니다.

```
powershell -ExecutionPolicy Bypass -File bundle.ps1
```

Mac: `dist/rapps.app`과 zip. 만든 Mac과 같은 종류의 CPU에서 실행됩니다. `--no-java`를 붙이면 Java를 빼고 만듭니다.

```
./bundle.sh
```

### 새 버전 내기

1. `Cargo.toml`의 버전과 `.github/release-notes.md`를 고쳐 `main`에 올립니다.
2. `v0.3.0`처럼 태그를 푸시합니다.
3. Windows와 Mac에서 각각 만든 zip을 GitHub 릴리스에 직접 올립니다.

PR을 올리면 GitHub Actions가 Windows와 Mac에서 테스트하고 묶음을 만듭니다.

### 설정 파일

`data` 폴더에 있으며 없으면 새로 만들어집니다. 서명 키는 [위](#서명-키)를 보세요.

- `columns.txt`: 열 너비
- `jadx.txt`: 설정에서 지정한 jadx-gui 위치
- `projects.txt`: 설정에서 지정한 작업 폴더 위치
- `flat.txt`: 입체 화면을 껐을 때만 있음

### 실제 폰으로 테스트

`cargo test`에는 들어 있지 않으며 하나씩 골라 실행합니다. 추출을 시험하려면(PowerShell):

```
$env:RAPPS_SERIAL = "adb devices에 나온 시리얼"
$env:RAPPS_PACKAGE = "패키지 이름"
$env:RAPPS_OUT = "결과를 저장할 폴더"
cargo test phone -- --ignored --nocapture
```

| 테스트 | 내용 |
|---|---|
| `round_trip` | 설치, 추출, 디컴파일, 컴파일, **삭제**까지. 위 세 값에 더해 `RAPPS_APKS`에 APK 파일을 `;`로 이어 적음. 이미 설치된 앱이면 시작하지 않음. `RAPPS_EDIT`에 `원래글자=바꿀글자`를 적으면 디컴파일한 파일을 고친 뒤 컴파일 |
| `the_same_from_the_phone_and_from_files` | 폰에서 가져온 것과 파일로 준 것의 디컴파일 결과 비교(`RAPPS_SERIAL`, `RAPPS_PACKAGE`) |
| `every_icon`, `split_app` | 이름과 아이콘 읽기. 필요한 값은 `src/art.rs`의 설명에 있음 |

### 소스 파일

| 파일 | 내용 |
|---|---|
| `src/main.rs` | 시작: 창 만들기 |
| `src/app.rs` | 창의 상태와 화면 배치, 종료 |
| `src/app/list.rs` | 기기와 앱 목록, 상태 표시줄 |
| `src/app/workspace.rs` | 작업창 |
| `src/app/dialogs.rs` | 설정, 질문, 결과 창 |
| `src/app/jobs.rs` | 파일 열기, 추출, 디컴파일, 컴파일, 설치 시작 |
| `src/app/tests.rs` | 화면 테스트 |
| `src/adb.rs` | adb 서버와 통신: 기기 추적, 앱 목록, 파일 복사 |
| `src/export.rs` | APK 추출과 병합(APKEditor 실행) |
| `src/file.rs` | 받은 APK 파일 읽기: 앱 정보, 묶음 풀기, 내용 비교 |
| `src/project.rs` | 작업 폴더: 디컴파일과 컴파일(APKEditor 실행) |
| `src/parts.rs` | 앱의 코드를 나눠 동시에 디컴파일하고 컴파일 |
| `src/case.rs` | 대소문자만 다른 파일 이름 구분 |
| `src/work.rs` | 작업창 기능: 설치, 삭제, 콘솔, jadx 열기 |
| `src/sign.rs` | APK 서명(v2) |
| `src/settings.rs` | 저장 위치와 설정 파일 |
| `src/art.rs` | 앱의 이름과 아이콘: 폰에서 읽기, 그리기, 보관 |
| `src/res.rs` | APK의 리소스 표와 바이너리 XML 읽기 |
| `src/stage.rs`, `src/stage.wgsl`, `src/blit.wgsl` | 작업창의 입체 블록: 그래픽 카드로 그리기, 부담 조절 |
| `src/icons.rs` | 화면 아이콘 |
| `src/theme.rs` | 색, 글자 크기, 간격. [rhex](https://github.com/helord/rhex)의 테마에서 시작 |
| `src/os/windows.rs`, `src/os/macos.rs` | OS마다 다른 부분: 콘솔, 폴더 열기, 프로세스, 찾는 위치 |

## 포함된 프로그램

| 프로그램 | 라이선스 | 들어 있는 곳 |
|---|---|---|
| [APKEditor](https://github.com/REAndroid/APKEditor) 1.4.9 | Apache License 2.0 ([전문](assets/APKEditor-LICENSE.txt)) | 실행 파일 |
| [Pretendard](https://github.com/orioncactus/pretendard) 1.3.9 | SIL Open Font License 1.1 ([전문](assets/Pretendard-LICENSE.txt)) | 실행 파일 |
| [Phosphor](https://github.com/phosphor-icons/core) ([egui-phosphor](https://github.com/amPerl/egui-phosphor)) | MIT ([전문](assets/Phosphor-LICENSE.txt)) | Mac용 실행 파일 |
| OpenJDK(필요한 모듈만) | GPLv2 + Classpath Exception (`jre`의 `legal` 폴더) | 배포판의 `jre` 폴더 |
| adb (Android 오픈소스 프로젝트) | Apache License 2.0 (`platform-tools`의 `NOTICE.txt`) | 배포판의 `platform-tools` 폴더 |

배포할 때는 라이선스 파일을 함께 넣어 주세요. `bundle.ps1`과 `bundle.sh`는 알아서 넣습니다.

Windows에서는 smali 파일의 이름을 더 빨리 정하도록 고친 APKEditor 클래스 세 개를 함께 씁니다. 무엇을 고쳤는지는 [assets/names](assets/names)에 있으며, 원본 jar는 그대로입니다. 리소스 표를 한 번에 모아 쓰는 클래스 하나는 Windows와 Mac 모두에서 씁니다. APKEditor를 올리면 `assets/names/make.py`를 다시 실행하세요.
