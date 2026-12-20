Coy 스파이크 프로그램 (ADR 0001의 S1, S2)

이 묶음에는 데스크톱을 GPUI로 옮기기 전에 확인할 두 가지 시험 프로그램이 들어 있습니다.
저장한 보고서 파일은 판정에 사용됩니다.

S1 · 한글 조합 시험 (coy-spike-ime)
  1. 실행하십시오. 윈도에서는 coy-spike-ime.exe, 리눅스에서는 ./coy-spike-ime 입니다.
  2. 입력란 3개에 "안녕하세요", "닭볶음탕", "값없이"를 입력하십시오.
     조합 중에 Backspace, 다른 입력란 누르기, 한자 변환, 한/영 전환도 해 보십시오.
  3. 맞게 보인 항목에 표시하고 [보고서 저장]을 누르십시오.
     보고서는 실행한 폴더(쓸 수 없으면 홈 폴더)에 저장되고 클립보드에도 복사됩니다.
  돌려 볼 환경: 윈도 11(MS IME), GNOME Wayland와 IBus, KDE Wayland와 fcitx5, X11과 fcitx5.
  X11과 fcitx5: fcitx5 설정의 애드온 탭에서 X 입력기(XIM)를 열고 On The Spot 옵션을 켠 뒤 fcitx5를 다시 시작하면
  조합 중인 글자가 입력란 안에 보입니다. 꺼져 있으면 입력란 옆 작은 창에 보입니다. 두 상태에서 각각 보고서를 저장하십시오.

S2 · 엔진 프레임 시험 (coy-spike-frames)
  1. coy-frame-producer와 같은 폴더에서 coy-spike-frames를 실행하십시오.
  2. 왼쪽 화면을 눌러 포커스를 준 뒤 마우스를 움직이고 한글을 입력해 보십시오.
  3. [1배]와 [2배]를 각각 30초 이상 돌린 뒤 [보고서 저장]을 누르십시오.

리눅스에서는 libxkbcommon, libxkbcommon-x11, libxcb, freetype과 Vulkan 드라이버가 필요합니다.
