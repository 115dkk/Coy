Coy 프리릴리스 (데스크톱과 코어)

이 묶음에는 Coy 데스크톱 앱과 그 앱이 쓰는 코어 프로그램이 함께 들어 있습니다.

실행
  윈도에서는 coy-desktop.exe를, 리눅스에서는 ./coy-desktop을 실행하십시오. 앱이 core 폴더의 coyd를 찾아 코어를 띄우고
  연결합니다. core 폴더를 옮기거나 이름을 바꾸면 앱이 코어를 찾지 못합니다.
  터미널에서 쓰려면 core 폴더의 coy(윈도에서는 coy.exe)를 실행하십시오. 데스크톱과 같은 코어에 연결합니다.

데이터
  Coy는 홈 폴더의 .coy 폴더에 데이터를 저장하고, 설치된 Mixdog의 데이터는 읽거나 바꾸지 않습니다.
  Coy를 처음 실행할 때 Mixdog 폴더가 있으면 그 데이터를 가져올지 고르는 화면이 나옵니다.

알려진 제한
  - 서명하지 않은 프로그램입니다. 윈도에서 SmartScreen 경고가 나오면 [추가 정보]를 누른 뒤 [실행]을 누르십시오.
  - 스스로 업데이트하지 않습니다. 새 버전은 릴리스 페이지에서 받아 별도 폴더에 풀고 실행하십시오. 이전 버전의 코어가 아직
    실행 중이면, 앱에서 그 코어가 하던 작업을 마치게 한 뒤 종료할 수 있습니다.
  - 작업 창의 페이지 탭은 localhost처럼 이 컴퓨터가 띄운 페이지만 엽니다. 다른 주소는 평소에 쓰는 브라우저로 열립니다.
  - 에이전트는 아직 이 브라우저 엔진을 쓰지 못합니다. 그래서 web_fetch는 브라우저로 렌더링해야 읽을 수 있는 페이지를 읽지
    못하고, office는 HTML로 문서를 만들지 못합니다.
  - 리눅스에서는 libxkbcommon, libxkbcommon-x11, libxcb, freetype과 Vulkan 드라이버가 필요합니다. 페이지 탭에는 EGL(libEGL)도
    필요합니다. 페이지의 한글이 네모로 나오면 'Noto Sans CJK KR' 글꼴을 설치하십시오.

라이선스
  맨 위의 LICENSE와 licenses 폴더는 coy-desktop에 해당합니다. 브라우저 엔진(core/native-tools/engine)의 고지는 그 폴더의
  rust-crates-engine-NOTICE.txt에 있습니다. core 폴더 안의 LICENSE와 licenses 폴더는 코어 프로그램에 해당합니다.
