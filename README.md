<p align="center">
  <img src="docs/images/banner.png" alt="Orvit Protocol">
</p>

<h1 align="center">Orvit Protocol</h1>

<p align="center">
  <img src="https://img.shields.io/badge/Rust-1.85%2B-DEA584?style=for-the-badge&logo=rust&logoColor=white" alt="Rust 1.85+">
  <img src="https://img.shields.io/badge/version-1.0.0-5E6AD2?style=for-the-badge" alt="version 1.0.0">
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?style=for-the-badge" alt="Windows 10 | 11">
  <img src="https://img.shields.io/badge/VMC-Protocol-26A544?style=for-the-badge" alt="VMC Protocol">
</p>

모션캡처 장비에서 받은 데이터를 VMC 프로토콜로 보내주는 Windows 프로그램입니다.

광학 바디(ChingMu, OptiTrack, Vicon), iPhone 얼굴 트래킹, StretchSense 장갑을 액터 단위로 묶어서 Warudo, VSeeFace, Unity, VRChat 등으로 내보냅니다. 여러 명이 같이 나오는 방송에서 쓰려고 만들었습니다.

![actors](docs/images/actors.png)

## 기능

- 바디: ChingMu (CMAvatar / CMTracker), OptiTrack Motive (NatNet), Vicon DataStream, 다른 VMC 앱
- 얼굴: FaceMotion3D, iFacialMocap
- 손가락: StretchSense Hand Engine
- 소품: ChingMu 트래커, OptiTrack 리지드바디
- 액터마다 출력 포트 여러 개, 좌우 반전, 표정/손가락 증폭
- 녹화, 멀티트랙 재생
- BVH / FBX / Unity .anim 내보내기
- VRChat OSC 트래커
- 3D 뷰, VMC 모니터, 테스트 신호
- 로컬 API, CLI, MCP

<img src="docs/images/devices.png" width="49%"> <img src="docs/images/viewer.png" width="49%">
<img src="docs/images/recording.png" width="49%"> <img src="docs/images/monitor.png" width="49%">

## 성능

액터 3명(바디 120Hz, 얼굴 60Hz, 장갑 90Hz)을 넣고 10분 동안 돌려 본 결과입니다.

![soak test](docs/images/soak-10min.svg)

- 메모리 5MB 정도, 녹화하는 동안 7MB
- CPU 3% (코어 1개 기준)
- 입력 받아서 내보내기까지 0.1ms
- 프레임 간격 8.33ms, 99.9%가 8.6ms 안

1~9분 사이에는 일부러 패킷을 1% 버리고 순서를 섞었고, 중간에 Motive 재시작, iPhone 끄기, CPU 100% 같은 것도 넣어 봤습니다. 일부러 끊은 구간 말고는 33ms(60fps 기준 2프레임) 넘게 끊긴 적이 없었습니다.

Ryzen 7 9800X3D, 32GB, Windows 11에서 같은 PC 안(루프백)으로 잰 값이라 실제 네트워크 지연은 빠져 있습니다. 화면을 띄우면 WebView2가 따로 200~500MB 정도 씁니다.

## 사용법

1. `orvit.exe` 실행 후 로그인, 라이선스 등록
2. 새 씬 만들기
3. 입력 장치에서 쓰는 장비 켜기
4. 액터를 만들고 입력 소스를 인체 그림 슬롯에 드래그
5. 받는 앱에서 VMC 포트 맞추기 (기본 39539)

Warudo는 캐릭터 > Setup Motion Capture에서 얼굴, 포즈 둘 다 VMC로 고르면 됩니다.

장비 없이 연결만 확인하고 싶으면 테스트 신호를 보내보세요. 팔 흔드는 아바타가 나오면 정상입니다.

```
orvit test-signal --to 127.0.0.1:39539
```

ChingMu는 `CMVrpn.dll`, Vicon은 `ViconDataStreamSDK_C.dll`이 필요합니다. 받는 곳은 [sdk/README.md](sdk/README.md)에 적어 뒀습니다.

### 명령줄

```
orvit headless --scene <씬>              창 없이 실행
orvit export-bvh <take.orv>
orvit export-fbx <take.orv> [--character <캐릭터.fbx>]
orvit export-anim <take.orv>
orvit monitor [포트]
orvit test-signal --to <IP:포트>
orvit status | record start | play <테이크> | logs -f   실행 중인 앱 제어
orvit connect <에이전트>                  Claude Code, Codex, Cursor 등에 MCP 연결
orvit update                             새 버전 확인
```

전체 목록은 `orvit --help`, 로컬 API는 [docs/api.md](docs/api.md) 참고.

## 빌드

개발 환경

- Windows 11, Rust 1.85 이상 (MSVC)
- Node.js 20 이상

```
npm --prefix ui install
npm --prefix ui run build
cargo build --release
```

`ui/`를 먼저 빌드해야 `orvit.exe`에 화면이 들어갑니다. 화면만 수정할 때는 `npm --prefix ui run dev`로 띄우고 `http://localhost:5173/?demo`로 들어가면 목업 데이터로 볼 수 있습니다.

테스트는 `cargo test --workspace`, 배포용 zip은 `scripts\package.ps1`로 만듭니다.

## TODO

- [ ] 라이선스 서버 연동 (지금은 아무 값이나 통과)
- [ ] 로그인 화면 캐릭터 그림 교체
- [ ] 테이크 재생 중에도 다른 액터 실시간 송출 유지
- [ ] Manus 장갑

## License

Proprietary
