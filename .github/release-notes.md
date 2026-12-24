아래 Assets에서 쓰는 컴퓨터에 맞는 파일을 받으세요.

| 컴퓨터 | 파일 |
|---|---|
| Windows | `rapps-0.1.2-windows-x64.zip` |
| Mac (Apple Silicon, M1 이후) | `rapps-0.1.2-macos-arm64.zip` |

## 바뀐 점

- **macOS를 지원합니다.** Intel Mac용은 아직 없습니다.
- 디컴파일 (-r) 후 컴파일한 앱이 실행 중 꺼지거나 아이콘이 깨지던 문제를 고쳤습니다. `x6.xml`과 `X6.xml`처럼 대소문자만 다른 리소스가 빠지던 문제입니다. 이전에 만든 작업 폴더도 다시 컴파일하면 됩니다.

## Windows 업데이트

1. rapps 닫기
2. 새 zip을 기존 rapps 폴더 위에 덮어쓰기 (`work`, `data`는 유지됩니다)

## Mac 설치

1. zip을 풀고 `rapps.app`을 응용 프로그램 폴더로 옮기기
2. 처음 열 때 막히면 시스템 설정 → 개인정보 보호 및 보안에서 **그래도 열기** 누르기
3. 디컴파일한 코드를 보려면 터미널에서 `brew install jadx`
