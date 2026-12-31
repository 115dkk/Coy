# Coy

[English](README.md) | **한국어**

Coy는 AI 사용 툴입니다. AI가 컴퓨터의 파일과 명령어, 브라우저를 직접 다루며 일합니다. 코딩에 가장 공을 들이지만, 대화 하나에 이런저런 일을 맡기는 용도로 써도 좋습니다. 왜 이렇게 만드는지는 [Coy는 무엇인가](docs/what-coy-is.ko.md)에 썼습니다.

[Mixdog 1.5.7](https://github.com/tribgames/mixdog)을 바탕으로 다시 만들고 있습니다. 윈도와 리눅스용 네이티브 데스크톱 앱이 있고, 이름과 데이터 폴더가 따로 있어 Mixdog와 함께 설치해 쓸 수 있으며, 지침을 모델마다 따로 정할 수 있습니다. 안드로이드 휴대폰을 연결하면 개발자가 운영하는 서버를 거치지 않고 휴대폰에서 일을 시킬 수 있습니다.

다시 만드는 이유와 결정은 [docs/adr/](docs/adr/)에, 프로젝트에서 쓰는 용어는 [CONTEXT.md](CONTEXT.md)에 정리했습니다.

## 프로젝트 현황

Coy는 프리릴리스만 배포합니다. 1.0.0보다 낮은 버전은 모두 프리릴리스입니다. 서명하지 않은 프로그램이고, 새 프리릴리스에서 이전 프리릴리스의 동작이 바뀔 수 있습니다.

프리릴리스에는 다음이 들어 있습니다.

- **네이티브 데스크톱 앱**([ADR 0001](docs/adr/0001-desktop-on-gpui-phone-on-compose.md), [ADR 0015](docs/adr/0015-desktop-keeps-mixdog-screens-on-gpui-kit.md)): GPUI와 GPUI Kit로 만든 앱으로, 세션 목록, 대화 기록, 입력창, 승인 카드, 모델 제공자와 화면 설정, 처음 실행할 때의 설정 과정이 있습니다. Mixdog의 Electron 앱을 대신합니다.
- **코어와 터미널 프로그램**: 데스크톱과 터미널이 함께 연결하는 코어 `coyd`와 터미널 프로그램 `coy`입니다. `coyd`는 필요한 파일을 실행 파일 안에 담고 있어 자바스크립트 런타임 없이 동작합니다([ADR 0018](docs/adr/0018-coyd-carries-the-files-it-reads.md)).
- **페이지 탭**([ADR 0002](docs/adr/0002-browser-engine-in-a-daemon-owned-process.md), [ADR 0040](docs/adr/0040-gecko-shows-what-servo-cannot.md)): 작업 중인 사이트나 웹사이트를 대화 옆에서 볼 수 있습니다. 엔진은 격리된 별도 프로세스에서 실행되는 Servo이고, Servo로 볼 수 없는 사이트는 게코 엔진으로 열 수 있습니다. 게코 엔진은 처음 쓸 때 한 번 내려받습니다. Coy는 WebKit과 Blink를 쓰지 않습니다. 에이전트는 여기에 자기 탭을 따로 열어 사용하며, 로그인 정보도 따로 씁니다([ADR 0055](docs/adr/0055-agents-browse-in-tabs-of-their-own.md)).
- **평소 쓰는 Chrome, Edge, Firefox 연결**([ADR 0056](docs/adr/0056-a-person-shares-a-tab-of-their-own-browser.md)): 확장 프로그램을 설치하면 탭 하나를 골라 대화 하나에 맡길 수 있습니다. Firefox에서는 에이전트가 필요한 사이트나 지금 보고 있는 탭을 먼저 요청할 수도 있습니다([ADR 0061](docs/adr/0061-coy-asks-once-for-the-persons-firefox.md)). Coy나 휴대폰에서 한 번만 승인하면 되고, Firefox가 꺼져 있으면 Coy가 켭니다(임시로 설치한 확장 프로그램은 Firefox를 끄면 사라지므로 이때는 쓸 수 없습니다). 항상 허용한 사이트는 세 브라우저 모두 Coy가 직접 엽니다. 설정에서 켜야 사용할 수 있습니다.
- **안드로이드 앱**([docs/phone.md](docs/phone.md)): 집에서는 물론 USB 케이블이나 [다른 네트워크](docs/phone.md#from-another-network)로 연결해 대화를 이어 가고 파일을 주고받을 수 있습니다.
- **설치와 업데이트**([ADR 0028](docs/adr/0028-coy-installs-beside-its-older-version.md)): 관리자 권한 없이 설치하고 업데이트하거나, 관리자 권한으로 컴퓨터의 모든 계정에 설치할 수 있습니다. 이전 버전으로 되돌릴 수도 있습니다.
- **별개의 신원**([ADR 0007](docs/adr/0007-coy-coexists-with-mixdog.md)): Coy는 데이터를 `~/.coy`에 저장하고, 설치된 Mixdog의 데이터는 읽거나 바꾸지 않습니다. Coy를 처음 실행할 때 Mixdog 폴더가 있으면 그 폴더의 설정, 세션, 키를 Coy로 복사할지 고르는 화면이 나옵니다([ADR 0016](docs/adr/0016-mixdog-import-copies-a-quiet-folder.md)).
- **프롬프트 레이어**: 모델 계열별, 모델별로 직접 쓴 텍스트를 기본 규칙에 덧붙일 수 있습니다([ADR 0011](docs/adr/0011-user-prompt-layers-per-family-and-model.md), [docs/prompt-layers.md](docs/prompt-layers.md)).
- **사용자가 작성한 규칙으로 판정하는 자동 모드**([ADR 0013](docs/adr/0013-auto-mode-with-user-written-rules.md), [docs/auto-mode.md](docs/auto-mode.md)). 추론 강도는 언제나 사용자가 고른 값을 쓰고, 자동으로 정하지 않습니다([ADR 0012](docs/adr/0012-no-auto-reasoning-effort.md)).

아직 없는 것은 다음과 같습니다.

- **다른 도구를 위한 페이지 렌더링**. `web_fetch`로는 브라우저로 렌더링해야 하는 페이지를 읽을 수 없고, HTML로 Office 문서를 만들 수 없습니다.
- macOS와 iOS는 지원할 계획이 없습니다.

## 설치

[릴리스 페이지](https://github.com/115dkk/Coy/releases)의 최신 릴리스에서 설치 프로그램을 받으십시오.

- **윈도**: `coy-setup-win32-x64.exe`를 실행하십시오. "나만 사용"을 고르면 관리자 권한이 필요 없습니다. "이 컴퓨터의 모든 계정"을 고르면 `C:\Program Files\Coy`에 설치하며, 설치할 때와 업데이트할 때마다 윈도가 관리자 권한을 요청합니다. Coy는 서명하지 않은 프로그램이라 SmartScreen 경고가 나옵니다. **추가 정보**를 누른 뒤 **실행**을 누르십시오.
- **리눅스**: `chmod +x coy-setup-linux-x64`를 실행한 뒤 터미널에서 이 파일을 실행하십시오. `--all-accounts`를 붙이면 모든 계정이 쓸 수 있게 `/opt/coy`에 설치하고, `sudo`가 암호를 묻습니다. libxkbcommon, libxkbcommon-x11, libxcb, FreeType과 Vulkan 드라이버가 필요합니다. 게코 엔진을 쓰려면 GTK 3와 ALSA(`libgtk-3`, `libasound`)도 필요합니다.

설치 프로그램은 최신 버전을 내려받고, 이 저장소의 릴리스 워크플로에서 만든 파일로 확인될 때만 설치합니다. 설치한 뒤에는 Coy가 자동으로 업데이트됩니다. 새 버전은 하루에 한 번까지 백그라운드에서 내려받고, 다음에 Coy를 시작할 때 바뀝니다. 새 버전이 준비되면 앱 왼쪽 아래에 작은 표시가 나타납니다. **설정 → 정보**에서 알림만 받거나 확인하지 않도록 바꿀 수 있습니다. 모든 계정에 설치한 Coy에서는 새 버전을 같은 방식으로 내려받고, 표시를 눌러 나오는 버튼을 누르면 설치합니다. 새 버전이 두 번 시작되지 않으면 이전 버전이 다시 실행됩니다.

제거하려면 윈도 설정의 **설치된 앱**을 쓰거나 설치 프로그램을 다시 실행하십시오. `~/.coy`의 데이터는 삭제한다고 직접 선택하지 않는 한 남습니다.

### 설치 프로그램 없이 쓰기

`coy-<버전>-win32-x64.zip`과 `coy-<버전>-linux-x64.tar.gz`에 같은 내용이 들어 있습니다. `SHA256SUMS`로 파일을 확인하고 압축을 푼 뒤 `coy-desktop`(윈도에서는 `coy-desktop.exe`)을 실행하십시오. 앱은 옆에 있는 `core` 폴더에서 코어를 띄우므로 둘을 함께 두어야 합니다. 터미널에서 쓰려면 `core/coy`를 실행하십시오.

- 업데이트하려면 새 버전의 압축을 별도 폴더에 풀고 그 폴더의 앱을 실행하십시오. 새 버전이 나오면 앱 왼쪽 아래에 표시가 나타납니다. 이전 버전의 코어가 아직 실행 중이면, 앱에서 그 코어가 하던 작업을 마치게 한 뒤 종료할 수 있습니다.
- `coy-core-<버전>-<플랫폼>`에는 데스크톱 앱 없이 코어와 터미널 프로그램만 들어 있습니다.

배포 파일에 들어가는 변경이 머지될 때마다 새 프리릴리스가 자동으로 나옵니다.

## 네트워크 사용

Coy는 설정해 둔 모델 제공자에만 접속합니다. 작업을 맡길 때와 모델 목록이나 사용량을 확인할 때입니다. 그 밖에 스스로 접속하는 곳은 다음과 같습니다.

- **models.dev와 LiteLLM의 가격표**(`raw.githubusercontent.com`): 모델 이름, 문맥 크기, 가격을 시작할 때와 그 뒤로 가끔 받아 옵니다.
- **GitHub의 Coy 릴리스**: 새 버전이 있는지 확인합니다. 데스크톱 앱은 코어에 연결되고 1분 뒤에, 그 뒤로는 약 4시간마다 `api.github.com`에서 릴리스 목록을 받아 옵니다. 설치한 Coy는 새 버전도 내려받습니다(`github.com`, 파일은 `githubusercontent.com`에 있습니다). 자동으로 받는 것은 하루에 한 번까지입니다. 직접 압축을 푼 Coy는 새 버전이 있다고 표시만 합니다. 다른 웹 페이지를 열 때처럼 GitHub은 사용 중인 네트워크의 주소와 프로그램 이름이 `Coy`라는 것을 알게 되며, 사용자나 컴퓨터에 관한 다른 정보는 보내지 않습니다. **설정 → 정보 → 새 버전**에서 모두 끌 수 있습니다.
- **코어가 받아 오는 같은 릴리스 목록**: 터미널의 `coy`처럼 데스크톱 앱 없이 코어를 시작하면 코어가 시작할 때 한 번 받아 옵니다. 이 요청에는 실행 중인 버전도 들어갑니다. `~/.coy/data/mixdog-config.json`에 `"agent": {"update": {"auto": false}}`를 넣으면 받아 오지 않습니다.
- **메모리 런타임**: pgvector를 넣은 PostgreSQL 빌드(약 23 MB)를 Coy의 메모리를 처음 쓸 때 GitHub의 Coy 릴리스에서 한 번 내려받고, SHA-256으로 확인합니다. 코어를 시작할 때는 내려받지 않습니다.
- **게코 엔진**(약 85 MB): 페이지 탭에서 처음 쓰겠다고 하면 모질라 서버(`ftp.mozilla.org`)에서 한 번 내려받고, SHA-256으로 확인합니다.

## 문서

- [docs/adr/](docs/adr/): 결정마다 파일 하나로 정리했습니다.
- [CONTEXT.md](CONTEXT.md): 설계와 코드에서 쓰는 용어입니다.
- [docs/research/](docs/research/): 결정의 근거가 된 조사 자료와 출처입니다.

나머지 [docs/](docs/)의 상당 부분은 Mixdog가 코드에 관해 쓴 문서이고, Coy가 코드를 바꾸는 대로 다시 쓰고 있습니다.

## 빌드

코어는 `native/core`의 Rust 워크스페이스이고, `rust-toolchain.toml`에 고정된 Rust 1.99.1로 빌드합니다.

```sh
cd native/core
cargo build -p mixdog-cli --bin coyd -p mixdog-entry --bin coy
```

데스크톱은 `native/desktop`에 있는 별도 워크스페이스이고 Rust 1.100.1을 씁니다. rustup이 이 버전을 쓰도록 그 폴더에서 cargo를 실행하십시오. 리눅스에서는 위 라이브러리의 개발 패키지가 필요합니다.

```sh
cd native/desktop
cargo run -p coy-desktop
```

스크립트와 Node 테스트에는 Node.js 22.19 이상 또는 24가 필요합니다. 자세한 내용은 Mixdog 시절에 작성한 [docs/development.md](docs/development.md)를 보십시오.

## 테스트

`npm test`는 Node 테스트를, `cargo test`(또는 `cargo nextest run`)는 `native/core`와 `native/desktop`의 Rust 테스트를 실행합니다. CI는 리눅스와 윈도에서 이 테스트를 돌립니다([ADR 0014](docs/adr/0014-ci-and-pre-releases.md)). 코어의 테스트 모음은 [docs/testing.md](docs/testing.md)를 보십시오.

## 기여

밑바닥부터 다시 만드는 중이라 지금은 기여를 받지 않습니다. [CONTRIBUTING.ko.md](CONTRIBUTING.ko.md)를 보십시오. 보안 취약점은 [SECURITY.md](SECURITY.md)에 적힌 대로 비공개로 알려 주십시오.

## 라이선스

Coy는 Mixdog와 같은 Apache License 2.0입니다([LICENSE](LICENSE)). Mixdog의 고지는 [NOTICE.md](NOTICE.md)와 [LICENSES/](LICENSES/)에 그대로 남겨 두었습니다. GPL 코드를 꼭 들여와야 할 때만 GPL-3.0-or-later로 바꿉니다([ADR 0005](docs/adr/0005-gpl-switch-when-zed-code-lands.md)).

Mixdog는 tribgames의 프로젝트 이름입니다. Coy는 별개의 프로젝트입니다.

## 원작

Coy는 tribgames와 Mixdog 기여자들이 Apache License 2.0으로 공개한 코드를 바탕으로 합니다.

## 후원

[GitHub Sponsors](https://github.com/sponsors/115dkk)로 개발 비용을 후원할 수 있습니다. 후원금은 아래에 씁니다.

- AI 구독료
- AI 개발사들이 요구하는 하드웨어 키 비용
- 개발자의 주택담보대출 상환
