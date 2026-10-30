<p align="center">
  <img src="docs/images/banner.png" alt="Orvit Protocol" width="760">
</p>

모션캡처 장비에서 들어오는 바디, 얼굴, 손가락 데이터를 액터 단위로 묶어서 VMC 프로토콜로 내보내는 Windows 프로그램입니다. 받는 쪽은 Warudo, VSeeFace, Unity(EVMC4U), VRChat처럼 VMC를 받는 앱이면 됩니다.

광학 모캡, iPhone 얼굴 트래킹, 장갑을 PC 한 대에서 같이 돌리는 방송 환경을 생각하고 만들었습니다. 여러 명이 한 번에 들어가는 방송도 액터를 나눠서 처리하고, Rust로 작성해서 `orvit.exe` 하나로 실행됩니다.

![액터 화면](docs/images/actors.png)
*액터 화면. 아래 입력 소스를 인체 그림의 슬롯에 끌어다 놓으면 그 액터의 VMC 스트림이 됩니다.*

## 지원 장비

| 구분 | 장비, 앱 |
|---|---|
| 바디 | ChingMu (CMAvatar, CMTracker), OptiTrack Motive (NatNet 3.0~4.2), Vicon (DataStream SDK), 다른 VMC 앱 |
| 얼굴 | FaceMotion3D, iFacialMocap (iPhone, ARKit 52) |
| 손가락 | StretchSense Hand Engine |
| 소품 | ChingMu 트래커, OptiTrack 리지드바디 (`/VMC/Ext/Tra/Pos`) |
| 보내는 곳 | VMC를 받는 앱, VRChat OSC 트래커 |

OptiTrack은 NatNet을 UDP로 직접 읽어서 SDK가 필요 없습니다. ChingMu와 Vicon은 제조사 DLL이 있어야 합니다(아래 장비별 메모 참고).

그 밖에 이런 것들이 들어 있습니다.

- 액터마다 출력 대상 5곳, 좌우 반전, 얼굴과 손가락 증폭
- 모든 액터를 한 테이크로 녹화하고, 재생하면 같은 포트로 다시 송출 (구간 반복, 0.5~2배속, 재생 효과)
- BVH, FBX(본만 / 캐릭터 FBX에 적용), Unity `.anim`(얼굴) 내보내기
- 3D 뷰, 들어오는 VMC를 분석하는 모니터, 장비 없이 쓰는 테스트 신호
- 로컬 HTTP API, 명령줄 원격 제어, MCP 서버

| | |
|---|---|
| ![입력 장치](docs/images/devices.png) | ![3D 뷰](docs/images/viewer.png) |
| 입력 장치 | 3D 뷰 |
| ![녹화](docs/images/recording.png) | ![모니터](docs/images/monitor.png) |
| 녹화와 타임라인 | VMC 수신 모니터 |

## 안정성 테스트

방송 중에 프레임이 빠지거나 메모리가 계속 늘어나는지 보려고 10분짜리 테스트를 돌렸습니다.

가짜 Motive 서버(스켈레톤 3개, 120 Hz), 가짜 iPhone 3대(60 Hz), StretchSense 장갑 3쌍(90 Hz)이 데이터를 보내고, 액터 3명의 출력 포트에서 프레임 번호를 하나하나 확인했습니다. 1~9분 동안은 입력 패킷 1% 유실, 중복, 순서 뒤바뀜, 지터, 깨진 패킷을 계속 섞었고 중간중간 Motive 재시작, iPhone 꺼짐, 받는 앱 꺼짐, CPU 전 코어 100% 같은 상황을 일부러 만들었습니다. 1~6분은 녹화도 같이 돌렸습니다.

![10분 안정성 테스트](docs/images/soak-10min.svg)

| 항목 | 결과 |
|---|---|
| 메모리 (private) | 4.8~7.1 MB. 녹화가 끝나면 원래대로 돌아오고 핸들 수도 191~197에서 안 늘어남 |
| CPU | 코어 하나 기준 3.3% |
| 입력에서 출력까지 지연 | 중앙값 0.07~0.10 ms, 99% 0.16~0.24 ms |
| 프레임 간격, 장애 없을 때 | 중앙값 8.33 ms, 99.9% 8.5 ms |
| 프레임 간격, 입력 유실 등을 섞었을 때 | 99% 16.4 ms, 최대 27.8 ms |
| 프레임 간격, CPU 100%일 때 | 최대 26.4 ms |
| 누락 | 장애 없이 돌린 2분 동안 액터 3명 모두 14,317프레임 중 14,316 받음 (빠진 1개는 연결 직후 첫 프레임). 가장 긴 간격 9.0 ms |
| 복구 | Motive 일시정지 후 7 ms, Motive 재시작 후 0.38초, 받는 앱 다시 켠 후 4 ms |

입력 유실을 섞은 구간에서 간격이 16~25 ms로 튀는 건 보내는 쪽에서 빠진 프레임만큼 비는 것이고, 33 ms(60 fps 기준 두 프레임)를 넘긴 적은 일부러 끊은 구간 말고는 없었습니다.

테스트 PC는 Ryzen 9 9900X3D, 32 GB, Windows 11 Pro입니다. 모두 같은 PC 안에서(루프백) 잰 거라 실제 네트워크 지연은 빠져 있고, 위 숫자는 `orvit headless`로 잰 것입니다. 화면을 띄우면 WebView2 프로세스들이 따로 200~500 MB 정도를 씁니다.

## 시작하기

1. `orvit.exe`를 실행하고 로그인한 뒤 라이선스를 등록합니다.
2. 허브에서 **새 씬**을 만듭니다. 만들어 둔 씬은 더블클릭이나 Enter로 열고, 이름 변경, 복제, 삭제는 오른쪽 클릭 메뉴에 있습니다.
3. **입력 장치**에서 쓰는 장비를 켜고 주소와 포트를 맞춥니다. 초록 점과 `120 Hz` 같은 레이트가 보이면 데이터가 들어오는 중입니다.
4. **액터**에서 `+`로 액터를 만들고 아래 입력 소스 표의 항목을 슬롯(바디, 얼굴, 왼손, 오른손)에 끌어 놓습니다. 오른쪽 **출력 대상**에서 포트를 정합니다(기본 39539).
5. 받는 앱에서 VMC 수신 포트를 같은 번호로 맞춥니다.

장비 없이 받는 앱 연결만 확인하고 싶으면 **모니터 > 테스트 신호 > 신호 보내기**를 누르거나 아래처럼 실행하세요. 팔을 흔드는 아바타가 보이면 받는 쪽 설정은 맞는 겁니다.

```bash
orvit test-signal --to 127.0.0.1:39539
```

입력 장치와 출력은 씬이 열려 있는 동안만 동작합니다. 씬을 닫으려면 제목 표시줄의 씬 이름 메뉴에서 **허브로 나가기**를 고르면 됩니다.

### 받는 앱 설정

| 앱 | 설정 |
|---|---|
| Warudo | 캐릭터 > Setup Motion Capture에서 얼굴, 포즈 모두 VMC. 포트 39539 |
| VSeeFace | General settings > OSC/VMC receiver 켜고 포트 맞추기 |
| Unity (EVMC4U) | ExternalReceiver의 Port 맞추기. 모델을 이쪽 위치로 옮기고 싶을 때만 설정 > 출력 > 루트 위치 보내기를 켭니다 |
| VRChat | 설정 > VRChat 트래커에서 켜고 액터 선택 (포트 9000) |

아바타 자세가 꼬이면 대부분 모델의 T포즈에서 본 회전이 0이 아닌 경우입니다. VRM은 보통 문제없습니다.

### 장비별 메모

- **ChingMu**: `CMVrpn.dll`이 필요합니다. 실행 파일 옆, `sdk\chingmu\`, 데이터 폴더에서 자동으로 찾고 없으면 입력 장치 화면에서 경로를 지정하면 됩니다. 서버가 본 계층을 다시 보내지 않을 때는 마지막으로 받은 본 맵(`boneMaps\`)을 씁니다.
- **OptiTrack**: Motive의 Data Streaming에서 스트리밍을 켜고 Skeleton을 보내세요. Local/Global 좌표 모드는 알아서 판별하고 멀티캐스트, 유니캐스트 둘 다 됩니다.
- **Vicon**: `ViconDataStreamSDK_C.dll`과 같은 폴더의 의존 DLL이 필요합니다. 서브젝트의 T포즈가 Unity 휴머노이드 T포즈와 다르면 받는 앱에서 리타겟이 필요할 수 있습니다.
- **얼굴**: iPhone 앱에 이 PC의 IP와 수신 포트(기본 49983)를 넣습니다. 기기 IP를 비워 두면 처음 들어오는 iPhone에 자동으로 붙습니다.
- **손가락**: Hand Engine의 OSC 출력을 이 PC의 9400 포트로 보냅니다. 캐릭터별 리타겟 모델은 `models\` 폴더의 JSON입니다.

## 명령줄

```text
orvit                          GUI 실행
orvit headless [--scene 이름]   창 없이 실행 (Ctrl+C로 종료)
orvit export-bvh <take.orv>     BVH 내보내기 (--out, --fps)
orvit export-fbx <take.orv>     FBX 내보내기 (--out, --fps, --character <캐릭터.fbx>)
orvit export-anim <take.orv>    얼굴을 Unity .anim으로 (--out, --mesh-path Body/Face)
orvit monitor [포트]            들어오는 VMC 분석 (기본 39540)
orvit test-signal --to IP:포트  테스트 아바타 송출
공통 옵션: --data-dir <폴더>, -v (디버그 로그)
```

GUI나 headless로 실행 중이면 `http://127.0.0.1:9989`에 로컬 API가 열립니다. `orvit status`, `orvit record start`, `orvit play <테이크>`, `orvit logs -f` 같은 원격 명령과 MCP 서버(`orvit mcp`)가 이걸 씁니다. 엔드포인트와 인증은 [docs/api.md](docs/api.md)에 정리해 뒀습니다.

## 데이터 폴더

기본 위치는 `%APPDATA%\Orvit\Orvit Protocol\data`입니다. `orvit.exe` 옆에 `data` 폴더나 `portable.txt`가 있으면 그 폴더를 씁니다(포터블).

```text
settings.json      장치, 출력 설정
scenes\*.json      씬 (액터 매핑)
account.json       로그인, 라이선스 (비밀번호는 저장 안 함)
models\*.json      손가락 리타겟 모델
recordings\        녹화 (테이크마다 폴더, .orvs + 액터별 .orv)
boneMaps\          ChingMu 본 맵 캐시
logs\orvit.log     로그
```

## 빌드

Rust 1.85 이상, MSVC 빌드 도구(Visual Studio C++ 워크로드 + Windows SDK), Node.js 20 이상이 필요합니다. 화면(`ui/`, React + Tailwind)을 먼저 빌드해야 `orvit.exe` 안에 들어갑니다. 실행할 때는 Windows 10/11에 기본으로 있는 WebView2를 씁니다.

```bash
npm --prefix ui install
npm --prefix ui run build
cargo build --release
```

화면만 고칠 때는 `npm --prefix ui run dev`로 띄우면 브라우저에서 목업 데이터로 볼 수 있습니다. 주소 뒤에 `?demo`를 붙이면 액터 3명이 들어와 있는 상태가 됩니다.

```bash
cargo test --workspace
```

배포용 폴더와 zip은 `scripts\package.ps1`로 만듭니다. `-Portable`을 붙이면 포터블판이 나옵니다.

## 알려진 문제

- 로그인과 라이선스 등록은 아직 서버 검증 없이 통과합니다 (`crates/orvit-app/src/account.rs`).
- 로그인 화면의 캐릭터 그림은 임시입니다. 출시 전에 바꿔야 합니다 (`ui/src/assets/login/README.md`).
- 테이크를 재생하는 동안에는 재생 중인 트랙이 없는 액터도 실시간 송출이 멈춥니다.
- Manus 장갑은 아직 지원하지 않습니다.

## 문서

- [docs/architecture.md](docs/architecture.md) 구조와 스레드, 데이터 흐름
- [docs/vmc-output.md](docs/vmc-output.md) 보내는 VMC 메시지 형식
- [docs/api.md](docs/api.md) 로컬 API, 명령줄, MCP
- [docs/design.md](docs/design.md) 화면 디자인 규칙
