# Coy

[English](README.md) | **한국어**

Coy는 오픈소스 코딩 에이전트 [Mixdog 1.5.7](https://github.com/tribgames/mixdog)을 바탕으로, 원본과 다른 방향으로 다시 만드는 포크입니다. Windows와 Linux용 네이티브 데스크톱 앱, 개발자가 운영하는 서버를 거치지 않는 안드로이드 원격 조종, 모델마다 따로 고르는 하네스를 목표로 합니다.

아직 아무것도 다시 만들지 않았습니다. 지금 이 저장소의 코드는 이름까지 Mixdog 1.5.7 그대로이고 업데이트도 Mixdog 쪽에서 받으므로, Coy를 기대하고 설치하거나 빌드하지 마십시오.

다시 만드는 이유와 결정은 [docs/adr/](docs/adr/)에, 프로젝트에서 쓰는 용어는 [CONTEXT.md](CONTEXT.md)에 정리했습니다.

## 프로젝트 현황

Coy는 2026-12-20에 Mixdog를 포크해 시작했습니다. 지금까지는 설계만 있습니다. 어떤 기술로 만들지 정해서 [#1](https://github.com/115dkk/Coy/pull/1)에 기록했습니다.

계획한 작업:

1. 네이티브 GUI([ADR 0001](docs/adr/0001-desktop-on-gpui-phone-on-compose.md)). Electron 데스크톱 앱을 GPUI와 GPUI Kit으로 만든 Rust 앱으로 바꿉니다. 먼저 두 가지를 실험합니다. Windows와 Linux에서 한글이 제대로 조합되는지, 그리고 브라우저 엔진이 렌더링한 페이지를 초당 30프레임으로 표시할 수 있는지입니다. 둘 중 하나라도 실패하면 Qt 6 QML로 갑니다.
2. 브라우저 엔진([ADR 0002](docs/adr/0002-browser-engine-in-a-daemon-owned-process.md)). WebKit과 Blink는 쓰지 않습니다. 브라우저 창, Browser Use, 웹 페이지 렌더링을 별도 프로세스의 Servo로 옮기고, Servo가 아직 처리하지 못하는 사이트는 사용자 PC의 Firefox를 WebDriver BiDi로 조종해 처리합니다.
3. 원격 조종([ADR 0003](docs/adr/0003-direct-remote-connections-without-a-developer-relay.md)). 휴대폰이 PC에 직접 연결합니다. 같은 공유기에 있을 때, 앱이 공유기 포트를 열었거나 사용자가 포트포워딩을 해 두었을 때, 고정 주소가 있을 때 연결할 수 있습니다. Mixdog의 중계 서버는 없애고, iOS와 macOS도 지원하지 않습니다.
4. 하네스 프로필([ADR 0006](docs/adr/0006-per-model-harness-profiles.md)). 모델마다 프롬프트, 도구 구성, 타임아웃, 맥락 관리 방식을 따로 정합니다. 어느 모델에 무엇을 줄지는 Terminal-Bench로 재서 정합니다.
5. 별개의 신원([ADR 0007](docs/adr/0007-coy-coexists-with-mixdog.md)). Coy만의 이름, 데이터 폴더, 업데이트 출처를 써서 Mixdog를 건드리지 않고 나란히 설치되게 합니다.

## 주요 기능

아직 없습니다. Coy만의 기능은 위의 작업에서 시작합니다.

## 설치

아직 설치할 것이 없습니다. 쓸 만한 결과물이 나오면 [릴리스 페이지](https://github.com/115dkk/Coy/releases)에 올리겠습니다. 그전까지 동작하는 코딩 에이전트가 필요하면 [Mixdog](https://github.com/tribgames/mixdog)을 쓰십시오.

## 문서

- [docs/adr/](docs/adr/): 결정마다 파일 하나로 정리했습니다.
- [CONTEXT.md](CONTEXT.md): 설계와 코드에서 쓰는 용어입니다.
- [docs/research/](docs/research/): 결정의 근거가 된 조사 자료와 출처입니다.

나머지 [docs/](docs/)는 지금 코드가 어떻게 동작하는지에 대한 Mixdog의 문서입니다.

## 빌드

지금은 Mixdog와 같은 방식으로 빌드합니다. Node.js 22.19 이상(또는 24)과, `rust-toolchain.toml`에 고정된 Rust 1.99.1이 필요합니다. 자세한 내용은 [docs/development.md](docs/development.md)를 보십시오. 다시 만드는 작업이 들어오면서 바뀔 예정입니다.

## 테스트

Mixdog의 테스트를 그대로 씁니다. `npm test`, `npm test --prefix apps/desktop`, 그리고 `native/core` 워크스페이스의 Rust 테스트입니다. [docs/testing.md](docs/testing.md)를 보십시오.

## 기여

밑바닥부터 다시 만드는 중이라 지금은 기여를 받지 않습니다. [CONTRIBUTING.ko.md](CONTRIBUTING.ko.md)를 보십시오. 보안 취약점은 [SECURITY.md](SECURITY.md)에 적힌 대로 비공개로 알려 주십시오.

## 라이선스

Coy는 Mixdog와 같은 Apache License 2.0입니다([LICENSE](LICENSE)). Mixdog의 고지는 [NOTICE.md](NOTICE.md)와 [LICENSES/](LICENSES/)에 그대로 남겨 두었습니다. Zed의 코드를 처음 들여오는 커밋에서 GPL-3.0-or-later로 바꿀 예정입니다([ADR 0005](docs/adr/0005-gpl-switch-when-zed-code-lands.md)).

Mixdog는 tribgames의 프로젝트 이름입니다. Coy는 별개의 프로젝트이며, tribgames와 제휴하지 않았고 tribgames의 보증도 받지 않았습니다.

## 원작

Coy는 tribgames와 Mixdog 기여자들이 Apache License 2.0으로 공개한 코드를 바탕으로 합니다.

## 후원

[GitHub Sponsors](https://github.com/sponsors/115dkk)로 개발 비용을 후원할 수 있습니다. 후원금은 아래에 씁니다.

- AI 구독료
- AI 개발사들이 요구하는 하드웨어 키 비용
- 개발자의 주택담보대출 상환
