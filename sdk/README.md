# 장비 SDK

DLL은 저장소에 올리지 않습니다(`.gitignore`). 아래 공식 배포처에서 받아 이 폴더에 두면 앱이 자동으로 찾습니다. `scripts\package.ps1`은 이 폴더의 파일을 배포 폴더에 같이 넣습니다.

## chingmu/CMVrpn.dll

- 출처: ChingMu 공식 GitHub(CHINGMU | MOCAP, chingmu.com) <https://github.com/ChingMuVisionTech/ChingMuPythonSDKs> 의 `ChingmuDLL/CMVrpn.dll`
- x64, 의존성은 KERNEL32/WSOCK32뿐 (VC 런타임 불필요)
- SHA-256 `c206fbb391579ec0a73a396439108b2f67f177956fa0792d0806bc2e5b220b17`
- 참고: `CMPluginUnRegisterEndHierarchy`는 이 DLL에 없습니다(앱은 선택 함수로 처리).

## vicon/

- 출처: Vicon 공식 DataStream SDK 1.13.0 (<https://www.vicon.com/software/datastream-sdk/> 다운로드 섹션), Windows x64 MSI에서 설치 없이 추출
- `ViconDataStreamSDK_C.dll` + `ViconDataStreamSDK_CPP.dll` (C API), 헤더 `CClient.h`/`CTypeDefs.h`, 같은 패키지의 VC++ 2015-2022 런타임 DLL
- 라이선스: MIT (`LICENSE.txt`)
- SHA-256 (ViconDataStreamSDK_C.dll) `df154d7ca6212de197a4bde1870cea2fc36db1c1469bf0b891e764af4783c69f`
