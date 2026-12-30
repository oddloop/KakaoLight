# KakaoLight

> 비공식 서드파티 오픈소스 유틸리티입니다. 주식회사 카카오(Kakao Corp.)와 무관하며, 카카오톡 설치 폴더의 파일을 수정하거나 프로세스에 DLL을 주입하지 않습니다.

Qt6 기반 Windows PC 카카오톡(`KakaoTalkUI.exe`)을 **설치 파일 무변조** 상태로 외부에서 가볍게 띄우고, 트레이·창·단축키 UX를 다듬어 주는 단일 실행 파일 도구입니다.  
외부 Rust 크레이트 없이 **Pure Rust + Win32 FFI**만으로 작성했습니다.

---

## 하는 일

### 창 · 트레이 · 단축키 UX
- **즉반 토글 단축키 (기본 ``Alt+` ``, 변경 가능)**: 어느 창에서든 단축키 한 번으로 메인창과 열려 있던 여러 채팅창을 0-pixel 커튼 동기화로 지연·계단 현상 없이 한 프레임에 동시에 숨기고, 다시 누르면 원래 Z-order와 포커스 그대로 한 번에 복원합니다. 트레이 우클릭 → **`단축키 변경`**에서 프리셋(``Alt+` ``, `Alt+K`, `Alt+Q` 등)이나 **`직접 키 입력...`**으로 재시작 없이 바로 바꾸고 `config.json`에 자동 저장할 수 있습니다.
- **커스텀 프록시 트레이 아이콘 (`tray.ico`)**:
  - 좌클릭: 메인창 + 채팅창 일괄 토글 (`tray_toggle_chats`)
  - 우클릭: 주요 옵션 실시간 토글 및 재시작/종료 메뉴 (Explorer 재시작 시 자동 복구)
  - 자체 제작한 미니멀 말풍선 아이콘(`tray.ico`) 포함. 원하는 `.ico`로 바꾼 뒤 우클릭 → `트레이 아이콘 새로고침`으로 바로 교체할 수 있습니다.
- **원본 카톡 트레이 숨기기 (`hide_original_tray`)**: Win32 `NIS_HIDDEN`으로 중복 아이콘만 깔끔하게 숨깁니다. 우클릭 메뉴에서 언제든 바로 되돌릴 수 있습니다.
- **조용한 첫 실행 (`start_hidden`)**: 자동 로그인 상태라면 실행 시 창이 불쑥 뜨지 않고 트레이로 조용히 올라갑니다. (로그인/QR 화면은 숨기지 않습니다.)
- **알림 클릭 시 채팅창만 열기 (`solo_chat_on_notify`)**: 알림을 눌러 개별 채팅방을 열 때 메인창이 같이 따라 뜨는 동작을 억제합니다. 숨겨(스태시) 둔 채팅창도 알림 클릭이나 목록 더블클릭 시 Qt6 네이티브 복원으로 즉시 해당 창만(옵션 OFF 시 숨겨둔 창 전체를 뒤로 함께) 복원합니다.
- **최소화 시 트레이로 이동 (`minimize_to_tray`)**: 메인창을 최소화하면 작업표시줄 대신 트레이로 바로 숨기고, Qt6 네이티브 트레이 메시지(`0x8065`) 동기화로 닫기(`X`) 버튼도 꼬이지 않게 유지합니다.
- **작업표시줄 깜박임 차단 (`suppress_taskbar_flash`)**: `SHELLHOOK`으로 카카오톡 창의 주황색 깜박임만 선택적으로 끕니다.
- **기본 조용히 보내기 (`silent_send_default`, 기본 OFF)**: 켜면 채팅창의 일반 `Enter` 입력과 `전송` 버튼 클릭을 외부 UI Automation으로 가로채어 팝업 깜빡임 없이(0-pixel 투명 클로킹) `전송 옵션 → 조용히 보내기`로 보냅니다. 알림을 포함해 1회 일반 전송하고 싶을 때는 **`Ctrl + Enter`** 또는 **`Shift + 전송 클릭`**으로 바로 우회할 수 있습니다(`Shift + Enter`는 기존처럼 줄바꿈 유지). (끄면 훅/UIA가 즉시 해제되어 오버헤드 0)
- **창 애니메이션 끄기 (`disable_window_animations`, 기본 ON)**: 다른 앱의 Windows 애니메이션 설정은 건드리지 않고, 카카오톡 창에만 DWM 전환 비활성화(`DWMWA_TRANSITIONS_FORCEDISABLED`)를 적용해 토글·알림 복귀 시 작업표시줄 모션 없이 0프레임 즉반 스냅을 유지합니다.
- **전체화면 게임 가드 v3.0 (`fullscreen_game_pause`, 기본 `"auto"` — 무종료 스마트)**: `gdi32.dll`의 Windows 커널 API(`D3DKMTQueryVidPnExclusiveOwnership`, `D3DKMTOpenAdapterFromGdiDisplayName`, `D3DKMTCheckExclusiveOwnership`)로 **진짜 물리 독점 풀스크린(`owner 2|3`)**, **Windows 11 FSO 에뮬레이션(`owner 4`)**, **테두리 없는 창모드(`owner 0|1`)**를 커널 수준에서 정확히 구분합니다. 트레이 우클릭 → **`전체화면 게임 가드`**에서 실시간 전환·저장할 수 있습니다.
  - **스마트 무종료 (`"auto"`, 기본)**: **`KakaoTalkUI.exe`를 절대 종료·로그아웃하지 않습니다** (PC 자동 로그인 모바일 알림 0, `Alt+Tab` 0ms 즉반, 재기동 지연 0).
    - **물리 독점(FSE) 및 FSO 에뮬레이션(`owner 2|3|4`, `QUNS=3`)**: 어떠한 최상단 창도 띄우지 않아 `DXGI_STATUS_OCCLUDED` 게임 튕김을 원천 차단하고, 순정 카카오톡의 네이티브 전체화면 감지(`SETST st=2`)에 위임합니다. *(카카오톡 **설정 → 알림 → 전체화면에서 알림 받기** 해제를 권장합니다.)*
    - **테두리 없는 창모드 사각지대 보정 (`fullscreen_two_point_assist`, 기본 ON)**: 자동 숨김 작업표시줄 2px 띠·`WS_BORDER`·코너 오버레이 때문에 순정 카톡이 놓친 테두리 없는 창모드 게임(`owner 0|1`, `QUNS!=3`)에서만 `WS_EX_NOREDIRECTIONBITMAP` 무렌더링 **2픽셀 리전 헬퍼**를 띄워 무종료로 네이티브 자리비움(`pcActive=0`, `SETST st=2`)을 유도합니다. PresentMon ETW 실측 기준 `Hardware Composed: Independent Flip`(VRR/DirectFlip)을 유지하며, 포그라운드 이탈·단축키/트레이 호출·커서 코너 근접(48px)·FSE/FSO 전환·오버레이 가림 시 즉시 해제됩니다.
  - **독점 전체화면만 일시정지 (`"exclusive"`, 선택 레거시)**: 커널 확인 물리 독점 FSE(`owner 2|3`)이면서 순정 카톡도 놓친 사각지대에 한해 게임 프로세스당 1회 `WM_CLOSE` 정상 종료(`TerminateProcess` 미사용) 후 실제 게임 종료 시에만 복귀합니다. (테두리 없는 창모드·FSO는 절대 종료하지 않으며, 짧은 `Alt+Tab` 재실행 루프가 없습니다.)
  - 브라우저·영상 플레이어·터미널·IDE·오피스·보이스톡/페이스톡 통화 중·로그아웃 상태에서는 절대 개입하지 않습니다.
- **동기화 먹통 자동 복구 (`sync_guard_enabled`, 기본 ON)**: 절전 복귀·잠금 해제·Wi-Fi↔이더넷 경로 전환 등으로 카카오톡 UI는 살아 있는데 실시간 채팅(LOCO)만 좀비 소켓 상태로 멈추는 현상을 무변조(Zero-Mod)로 자동 감지·복구합니다.
  - Windows `NotifyRouteChange`·`NotifyAddrChange`·`WM_POWERBROADCAST`·`WM_WTSSESSION_CHANGE` 이벤트 수신 시 유휴 `EcoQoS`를 즉시 해제해 카톡 자체 재연결을 우선 보장합니다.
  - 그럼에도 ① `"대화내용을 불러오는 중 입니다."` 토스트가 15초 이상 고착되거나, ② 끊긴 로컬 IP에 묶인 좀비 TCP 소켓이 25초 이상 유지되거나, ③ 온라인 로그인 상태에서 LOCO 소켓이 60초 이상 끊기거나, ④ 네트워크 전환·절전 복귀 후 35초가 지나도 이전 LOCO 소켓이 갱신되지 않으면(백그라운드 대기 후) `WM_CLOSE` WAL-안전 재시작으로 자동 복구합니다.
  - 통화(보이스톡/페이스톡/라이브톡/화면공유) 중·로그아웃 상태·서버 실제 장애 시에는 절대 재시작하지 않으며, 5분 쿨다운·시간당 최대 3회 제한으로 무한 재시작을 원천 차단합니다. 트레이 우클릭 → **`동기화 먹통 자동 복구`**로 실시간 ON/OFF 가능합니다.
- **하단 광고 제거 (`cover_bottom_banner` / `cover_mode`)**: 트레이 우클릭 → **`하단 광고 제거`**에서 재시작 없이 실시간 전환·저장할 수 있습니다.
  - **잘라내기 (`"crop"`, 기본)**: WebView2 광고 컨테이너(자식/소유 Qt 팝업, MOMENT/AdFit, Legacy/Intermediate D3D 렌더러)를 숨기고, `WS_CAPTION|WS_THICKFRAME`을 그대로 유지한 채 `DWMWA_NCRENDERING_POLICY(DWMNCRP_DISABLED)` + 클라이언트 정렬 `SetWindowRgn` + 100% 투명 액자 리사이즈 그립(owned `WS_POPUP|WS_EX_LAYERED`, `RGN_DIFF`)으로 하단 광고·유령 그림자·흰 테두리 없이 창 밑단만 깔끔하게 컷팅합니다. **고스트 윤곽선 리사이즈(`crop_ghost_resize`, 기본 ON)**로 8방향 크기 조절 드래그 중 흰 테두리·광고 번쩍임을 없애고, 창 이동·Snap Assist도 유지합니다. `block_webview2: true` 환경과 다중 창 0-pixel 커튼 복원과도 충돌 없이 동작합니다.
  - **덮기 (`"child"` / `"popup"`)**: 테마(다크/라이트)에 맞춘 `WS_CHILD` 커버로 하단 배너만 가려 창 그림자·하단 리사이즈·Snap Assist까지 모두 유지합니다.
- **이모티콘 광고 팝업 자동 닫기 (`dismiss_emoticon_promo`, 기본 ON)**: 메인창 좌측 사이드바 `카카오 이모티콘샵` 버튼 옆에 반복적으로 뜨는 프로모션 말풍선(`QQuickPopupItem`)을 외부 UI Automation으로 감지해 메인창이 열릴 때 즉시 닫아줍니다. (숨김 상태에서는 포커스 뺏김 방지를 위해 동작하지 않으며, 일반 대화상자·메뉴는 구조·좌표 이중 검증으로 절대 건드리지 않습니다. 트레이 우클릭에서 실시간 ON/OFF 가능)

### 외부 경량화 & 메모리 관리
- **Zero-Modification**: 카카오톡 설치 폴더를 단 1바이트도 건드리지 않고 공식 환경변수와 표준 Win32 API만 사용합니다.
- **mimalloc 3.x 메모리 튜닝**: `MIMALLOC_PAGE_COMMIT_ON_DEMAND`, `MIMALLOC_PURGE_DECOMMITS`, `MIMALLOC_ARENA_RESERVE` 등으로 실제 커밋 메모리(Private Bytes)를 줄입니다.
- **WebView2 다이어트 모드 (기본)**: SmartScreen 등 브라우저 보안 기능은 그대로 유지한 채, GPU 비활성·단일 렌더러·백그라운드 부가 기능 축소 플래그(`webview2_diet_args`)로 결제·인증·웹 팝업 호환성과 경량화를 함께 챙깁니다.
  - WebView2 자체를 아예 띄우지 않으려면 `config.json`에서 `"block_webview2": true`로 두고, 결제/인증 등이 필요할 때만 `--with-webview`로 **순정 WebView2**(커스텀 플래그 없음)로 임시 재시작할 수 있습니다.
- **유휴 상태 EcoQoS & 워킹셋 양보 (`idle_trim_enabled`)**: 모든 창이 숨겨진 뒤 45초가 지나면 EcoQoS와 `EmptyWorkingSet`을 적용합니다. *(참고: `EmptyWorkingSet`은 가상 커밋을 해제하는 게 아니라 유휴 물리 페이지를 Windows Standby List로 내려 다른 활성 앱에 물리 RAM을 양보하는 동작이며, 창을 다시 열면 WinEvent로 즉시 EcoQoS를 해제합니다.)*
- **중복 실행 지연 제거**: 이미 떠 있는 상태에서 바로가기를 다시 눌러도 재기동 지연 없이 기존 창을 바로 포커스합니다.

---

## 환경

- Windows 10 / 11 (x64)
- **Qt6 기반 PC 카카오톡** (`KakaoTalkUI.exe`, 최신 64비트 버전)
- 설치 경로는 자동 탐색합니다 (`%LOCALAPPDATA%\Programs\Kakao\KakaoTalk`, `Program Files`, 레지스트리). 다른 폴더에 설치했다면 `config.json`의 `kakao_exe_path`에 직접 적으면 됩니다.

---

## 사용법

### 포터블로 바로 써보기 (기본, 시스템 변경 없음)
1. [Releases](../../releases)에서 `KakaoLight-win64.zip`을 받아 원하는 폴더에 풉니다.
2. 설정을 바꾸고 싶으면 `config.example.json`을 `config.json`으로 복사해 수정합니다.
3. `KakaoLight.exe`를 실행합니다.
   - 카카오톡이 꺼져 있으면 경량화 옵션으로 실행하고 워처를 붙입니다.
   - 이미 켜져 있으면 바로 트레이·단축키 워처만 붙습니다.
   - 기본 실행만으로는 레지스트리나 바로가기를 건드리지 않습니다.

### 평소처럼 쓰기 (선택: `--install` / `--uninstall`)
시작 메뉴·바탕화면 바로가기·자동 시작(`Run\Talk`)·`kakaotalk://` 링크까지 자동으로 `KakaoLight.exe`를 거치게 하려면 한 번만 실행해 두면 됩니다.

```powershell
# 바로가기 / 자동 시작 / URL 프로토콜 연결
.\KakaoLight.exe --install

# 100% 순정 카카오톡 상태로 원복
.\KakaoLight.exe --uninstall
```

카카오톡 업데이트 이후에도 훅을 자동으로 유지하려면 `config.json`에서 `"auto_repair_hooks": true`로 켜두면 됩니다.

---

## CLI 옵션

| 옵션 | 설명 |
| --- | --- |
| *(인자 없음)* | 카카오톡 실행 (이미 실행 중이면 포커스 복원 또는 워처 부착) |
| `--install` | 자동 시작(`Run\Talk`), `kakaotalk://` 프로토콜, 시작 메뉴/바탕화면 바로가기 연결 |
| `--uninstall` | 모든 훅과 바로가기를 순정 `KakaoTalkUI.exe`로 복구 |
| `--repair` | 훅/바로가기 조용히 재정비 |
| `--restart` | 카카오톡을 `WM_CLOSE`로 정상 종료 후 현재 `config.json`으로 재시작 |
| `--attach` | 실행 중인 `KakaoTalkUI.exe`에 워처/트레이/UX 기능만 부착 |
| `--with-webview` | 커스텀 플래그 없는 순정 WebView2로 임시 재시작 (결제/인증 등 필요 시) |
| `--doctor` | 경로·훅·설정 자가진단 출력 (`kakaolight_doctor.txt` 저장) |
| `--version`, `-V` | 버전 출력 |
| `--help`, `-h` | 도움말 출력 |

---

## 주요 설정 (`config.json`)

같은 폴더에 `config.json`이 없으면 아래 기본값으로 동작합니다. 전체 키는 [config.example.json](config.example.json)을 참고하세요.

| 키 | 기본값 | 설명 |
| --- | --- | --- |
| `kakao_exe_path` | `""` | 비어 있으면 자동 탐색. 커스텀 경로일 때 `KakaoTalkUI.exe` 또는 설치 폴더 지정 |
| `tray_icon_enabled` | `true` | 커스텀 프록시 트레이 아이콘 사용 |
| `tray_icon_path` | `"tray.ico"` | 트레이 아이콘 경로 (상대 경로는 `KakaoLight.exe` 폴더 기준) |
| `tray_toggle_chats` | `true` | 토글 시 열려 있던 채팅창도 함께 숨김/복원 (Z-order 유지) |
| `cover_bottom_banner` | `false` | `true` 시 하단 광고 제거 활성화 (트레이 메뉴에서 실시간 전환·저장 가능) |
| `cover_mode` | `"crop"` | `"crop"`(창 하단 컷팅 + 광고 WebView2 숨김) / `"child"`(덮기, 그림자·하단 리사이즈·스냅 유지) / `"popup"` |
| `crop_ghost_resize` | `true` | `"crop"` 모드 8방향 크기 조절 시 반투명 윤곽선(고스트 프레임)으로 드래그해 리사이즈 중 흰 테두리·광고 번쩍임 제거 (`false` 시 초저지연 실시간 리사이즈) |
| `dismiss_emoticon_promo` | `true` | 좌측 사이드바 `카카오 이모티콘샵` 옆 프로모션 광고 말풍선 팝업 자동 닫기 (트레이 메뉴에서 실시간 전환·저장 가능) |
| `toggle_hotkey` | ``"Alt+`"`` | 전역 토글 단축키 (트레이 우클릭 `단축키 변경`으로 실시간 변경·저장 가능, `""`이면 비활성화) |
| `silent_send_default` | `false` | `true` 시 채팅창 일반 `Enter`·`전송` 클릭을 기본 `조용히 보내기`로 리다이렉트 (`Ctrl+Enter` / `Shift+전송 클릭`으로 1회 일반 전송, `Shift+Enter` 줄바꿈) |
| `disable_window_animations` | `true` | 카카오톡 창에만 DWM 최소화·복귀·열기 애니메이션을 꺼 즉반 스냅 유지 (타 앱 영향 없음) |
| `fullscreen_game_pause` | `"auto"` | 전체화면 게임 가드 모드: `"auto"`(무종료 스마트 — 커널 D3DKMT 구분, FSE/FSO 무오버레이, 테두리 없는 창모드 사각지대 2px 무종료 보정) / `"exclusive"`(선택: 물리 독점 FSE 사각지대만 1회 `WM_CLOSE` 일시정지) / `"off"` |
| `fullscreen_two_point_assist` | `true` | `"auto"` 모드에서 테두리 없는 창모드(`KMT owner 0/1`) 사각지대 발생 시 `WS_EX_NOREDIRECTIONBITMAP` 2픽셀 무종료 보정 사용 (`false` 시 순수 관찰) |
| `fullscreen_pause_delay_sec` | `4` | `"exclusive"` 모드에서 물리 독점 FSE 사각지대 감지 후 일시정지까지 연속 대기 시간(초) |
| `fullscreen_resume_delay_sec` | `3` | `"exclusive"` 모드에서 게임 프로세스 종료 후 트레이로 조용히 자동 복귀하기까지 대기 시간(초) |
| `sync_guard_enabled` | `true` | 절전 복귀·네트워크 전환·무한 `"대화내용을 불러오는 중"` 고착 시 좀비 LOCO 동기화를 자동 감지해 WAL-안전 복구 |
| `start_hidden` | `true` | 로그인 상태에서 시작 시 트레이로 숨겨 기동 |
| `solo_chat_on_notify` | `true` | 알림 클릭으로 채팅창 열 때 메인창 자동 팝업 억제 |
| `minimize_to_tray` | `true` | 메인창 최소화 시 트레이로 숨김 |
| `suppress_taskbar_flash` | `true` | 카카오톡 창의 작업표시줄 깜박임 차단 |
| `hide_original_tray` | `true` | 원본 카카오톡 트레이 아이콘 숨김 |
| `idle_trim_enabled` | `true` | 유휴 상태 EcoQoS + 물리 RAM 워킹셋 양보 (기본 45초 대기 / 600초 주기) |
| `block_webview2` | `false` | `true` 시 WebView2 완전 차단 (필요할 때 `--with-webview`로 순정 WebView2 재시작) |
| `auto_repair_hooks` | `false` | `true` 시 기동·업데이트 시 레지스트리/바로가기 훅 자동 유지 |
| `clean_webview2_bloat` | `false` | `true` 시 기동 전 WebView2 불필요 캐시 디렉터리 정리 |

---

## 직접 빌드

외부 크레이트가 없어 `rustc`(MSVC 툴체인)와 Windows 10/11 SDK만 있으면 바로 빌드됩니다.

```powershell
.\build.ps1
```

빌드가 끝나면 현재 폴더에 `KakaoLight.exe`가 생성됩니다. 릴리스 페이지에는 소스 그대로 빌드한 바이너리와 `SHA256SUMS.txt`를 함께 올립니다.

---

## 라이선스

[MIT License](LICENSE)
