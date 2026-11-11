# 로컬 API, 원격 명령, MCP

앱이 켜져 있는 동안 `http://127.0.0.1:9989`에 HTTP API를 엽니다. 스크립트, `orvit status` 같은 원격 명령, AI 에이전트용 MCP 서버(`orvit mcp`)가 모두 이 API를 씁니다. 예전 앱의 에이전트 API(9989)를 새 앱 구조에 맞춰 옮긴 것입니다.

- **GUI**: 앱을 켜면 바로 열립니다. 허브(씬을 열기 전)에서도 응답하고, 씬이 필요한 요청은 `409 NO_SCENE_OPEN`을 돌려줍니다. API로 씬을 열거나 설정을 바꾸면 화면도 따라 바뀝니다.
- **headless**: `orvit headless`도 같은 API를 엽니다. API로 씬을 닫으면 프로세스는 계속 돌고 엔진만 멈춥니다. 창과 마찬가지로 이 PC에서 로그인하고 라이선스를 등록해 둬야 씬이 열립니다(`orvit.exe`에서 한 번 해 두면 됩니다).
- **설정**: 설정 > 로컬 API에서 켜고 끄거나 포트를 바꿉니다(`settings.json`의 `api.enabled`, `api.port`). 바꾸면 바로 다시 엽니다. 포트를 다른 프로그램이 쓰고 있으면 앱은 그대로 돌고, 설정 화면에 오류가 보입니다.

## 보안과 인증

- **127.0.0.1에만** 엽니다. 다른 PC에서는 접속할 수 없습니다.
- 데이터 폴더의 `agent-api.token`(처음 열 때 만드는 64자 토큰)을 `Authorization: Bearer <토큰>` 헤더로 보내야 합니다. 토큰이 없거나 틀리면 `401 UNAUTHORIZED`. 토큰은 로그에 남기지 않습니다.
  - 설치본 데이터 폴더: `%APPDATA%\Orvit\Orvit Protocol\data`, 포터블은 실행 파일 옆 `data`, `--data-dir`로 바꿀 수 있습니다.
  - 토큰을 바꾸려면 앱을 끄고 파일을 지운 뒤 다시 켭니다.
- `Host` 헤더가 `127.0.0.1`이나 `localhost`가 아니면 `400 BAD_HOST`(DNS 리바인딩 방지), `Origin` 헤더가 있으면 `403 BROWSER_ORIGIN_FORBIDDEN`(브라우저에서 부르지 못하게).
- 토큰 없이 받는 경로는 `GET /health`, `GET /openapi.json` 두 개뿐입니다.
- 본문은 `Content-Type: application/json`, 1 MB까지. 요청 하나에 연결 하나(keep-alive 없음), 동시 연결 32개.

## 응답

```json
{ "ok": true, "data": { ... }, "ts": 1793320474211 }
{ "ok": false, "error": { "code": "NO_SCENE_OPEN", "message": "열린 씬이 없어요. 먼저 씬을 열어 주세요.", "details": null }, "ts": 1793320474211 }
```

`message`는 사용자에게 그대로 보여 줄 수 있는 한국어입니다. 요청에 `X-Request-Id`(영문, 숫자, `._-` 100자까지)를 주면 응답에 그대로 돌려주고, 없으면 만들어 붙입니다.

| HTTP | 코드 | 뜻 |
|---|---|---|
| 400 | `VALIDATION_ERROR`, `INVALID_JSON`, `BAD_REQUEST`, `BAD_HOST`, `FIELD_UNKNOWN`, `INVALID_PATH`, `SCENE_INVALID`, `PLAYBACK_FAILED` | 요청 값이 잘못됨. 모르는 필드도 여기(오타가 조용히 무시되지 않게) |
| 401 | `UNAUTHORIZED` | 토큰 없음 또는 틀림. `details.token_file`에 토큰 파일 경로 |
| 403 | `BROWSER_ORIGIN_FORBIDDEN`, `LICENSE_REQUIRED` | 브라우저 요청, 또는 로그인/라이선스 없이 씬 열기 |
| 404 | `NOT_FOUND`, `SCENE_NOT_FOUND`, `ACTOR_NOT_FOUND`, `SOURCE_NOT_FOUND`, `TAKE_NOT_FOUND`, `LOG_NOT_FOUND`, `FILE_NOT_FOUND` | 없음 |
| 405 | `METHOD_NOT_ALLOWED` | `Allow` 헤더와 `details.allowed` |
| 409 | `NO_SCENE_OPEN`, `ALREADY_EXISTS`, `SCENE_IN_USE`, `PORT_CONFLICT`, `REVISION_CONFLICT`, `ALREADY_RUNNING`, `NOT_RUNNING`, `BUSY`, `NO_ACTORS`, `PORT_IN_USE` | 지금 상태로는 할 수 없음 |
| 411/413/415/431 | `LENGTH_REQUIRED`, `PAYLOAD_TOO_LARGE`, `UNSUPPORTED_MEDIA_TYPE`, `HEADERS_TOO_LARGE` | 요청 형식 |
| 429 | `TOO_MANY_STREAMS` | 이벤트 스트림 8개 초과 |
| 500 | `INTERNAL`, `EXPORT_FAILED` | 앱 쪽 오류. 로그 확인 |
| 503 | `BUSY` | 동시 연결 초과 |

### revision

`GET /v1/settings`, `GET /v1/scenes/current`, `GET /v1/scenes/{name}`은 내용 해시 `revision`을 같이 줍니다. 바꿀 때 `revision`을 같이 보내면, 그사이 화면이나 다른 클라이언트가 바꿨을 경우 `409 REVISION_CONFLICT`로 거절합니다(`details.revision`에 지금 값). 보내지 않으면 그냥 덮어씁니다.

## 엔드포인트

경로 파라미터는 `{name}`처럼 씁니다. GET/DELETE는 쿼리, 나머지는 JSON 본문으로 받습니다. MCP 도구 이름은 오른쪽 열과 같고, 도구 인자는 경로 파라미터와 쿼리/본문을 한 객체에 합친 것입니다(예: `open_scene` -> `{"name":"라이브 방송"}`). 정확한 스키마는 `GET /openapi.json`이나 `GET /v1/capabilities`에 있습니다.

### 앱

| 메서드 | 경로 | 도구 | 설명 |
|---|---|---|---|
| GET | `/health` | `get_health` | 생존 확인. 토큰 불필요. `{ok, api_version, mode, scene_open}` |
| GET | `/openapi.json` | | OpenAPI 3.1 문서. 토큰 불필요, 봉투 없음 |
| GET | `/v1/system/info` | `get_info` | 버전, PID, 가동 시간, 모드(gui/headless), 데이터 폴더, 열린 씬, 계정, API 포트와 토큰 파일 |
| GET | `/v1/system/local-ips` | `get_local_ips` | 이 PC의 IPv4 |
| GET | `/v1/capabilities` | | 모든 작업의 입력 스키마와 동작 힌트(읽기 전용, 파괴적, 멱등) |
| GET | `/v1/models` | `list_models` | 손가락 리타겟 모델 파일 |

### 실시간 상태, 설정, 출력

| 메서드 | 경로 | 도구 | 설명 |
|---|---|---|---|
| GET | `/v1/state` | `get_state` | 화면이 받는 텔레메트리와 같은 내용(소스, 발견한 대상, 액터 수신률, 글러브, 소품, 송출 카운터, 녹화, 재생) + `scene`. `?fields=actors,recording`으로 최상위 키만, `?skeleton=true`면 뼈대 좌표까지. `pps`는 직전 요청과 비교해 계산하므로 첫 요청은 `null` |
| GET | `/v1/metrics` | `get_metrics` | 송출 카운터, 액터별 수신률, 소스 상태, API 연결 수만 |
| GET | `/v1/settings` | `get_settings` | 전체 설정 + `revision` |
| PATCH | `/v1/settings` | `patch_settings` | `{"patch": {...}, "revision"?}`. JSON merge patch(RFC 7396): 객체는 합치고, 배열은 통째로 바꾸고, `null`은 기본값으로. 열린 씬이 없으면 파일만 바꿉니다. `api` 항목을 바꾸면 리스너도 다시 엽니다 |
| POST | `/v1/output/pause` | `set_output_paused` | `{"paused": true}` VMC 출력 멈춤/재개 |

예: `{"patch": {"output": {"mirror": true}, "vmc_in": {"enabled": true}}}`

### 씬

| 메서드 | 경로 | 도구 | 설명 |
|---|---|---|---|
| GET | `/v1/scenes` | `list_scenes` | 씬 파일 목록(최근 수정 순) + `current` |
| POST | `/v1/scenes` | `create_scene` | `{"name"}` 빈 씬 만들기(열지는 않음) |
| GET | `/v1/scenes/current` | `get_current_scene` | 열린 씬 내용, 문제 목록, `revision` |
| PUT | `/v1/scenes/current` | `put_current_scene` | `{"scene", "revision"?}` 씬을 통째로 바꾸고 저장 |
| POST | `/v1/scenes/current/close` | `close_scene` | 씬을 닫고 엔진, 소스를 멈춤. 진행 중이던 녹화는 저장해서 `saved`로 돌려줌. GUI는 허브로 |
| GET | `/v1/scenes/{name}` | `get_scene` | 씬 파일 내용 |
| DELETE | `/v1/scenes/{name}` | `delete_scene` | 지우기. 열린 씬은 `409 SCENE_IN_USE` |
| POST | `/v1/scenes/{name}/open` | `open_scene` | 열기. 이미 열린 씬이 있으면 엔진을 유지한 채 바꿈(`switched: true`). 로그인과 라이선스가 필요 |
| POST | `/v1/scenes/{name}/rename` | `rename_scene` | `{"new_name"}`. 열린 씬은 바꿀 수 없음 |
| POST | `/v1/scenes/{name}/duplicate` | `duplicate_scene` | "이름 복사본"으로 복사 |

### 액터 (열린 씬)

| 메서드 | 경로 | 도구 | 설명 |
|---|---|---|---|
| GET | `/v1/actors` | `list_actors` | 씬의 액터 설정 + `live`(바디/얼굴/손 Hz, 마지막 바디 경과 ms, 보낸 프레임, 대상) |
| GET | `/v1/actors/{id}` | `get_actor` | 하나 |
| PUT | `/v1/actors/{id}` | `put_actor` | 없으면 만들고 있으면 준 필드만 바꿈. 필드는 씬 파일의 액터와 같음(`name`, `enabled`, `body`, `face`, `fingers`, `fingers_left`, `fingers_right`, `finger_model`, `finger_amplify`, `thumb_amplify`, `face_amplify`, `outputs`). 다른 액터와 같은 (호스트, 포트)로 보내면 `409 PORT_CONFLICT`, `allow_conflict: true`면 저장하고 `warnings` |
| DELETE | `/v1/actors/{id}` | `delete_actor` | 지우기 |

예: `PUT /v1/actors/0` `{"name":"하루","body":{"backend":"chingmu","id":1},"face":1,"outputs":[{"port":39539}]}`

### 소스

| 메서드 | 경로 | 도구 | 설명 |
|---|---|---|---|
| GET | `/v1/sources` | `list_sources` | chingmu, optitrack, vicon, vmc_in, face, fingers 각각의 설정 켜짐, 연결 상태(stopped/connecting/connected/retrying/error), 오류, 내용 + 발견한 대상 |
| POST | `/v1/sources/{key}/reconnect` | `reconnect_source` | 설정이 같아도 다시 연결 |

소스 켜기/끄기와 주소는 설정(`PATCH /v1/settings`)으로 바꿉니다.

### 녹화, 테이크, 재생

| 메서드 | 경로 | 도구 | 설명 |
|---|---|---|---|
| GET | `/v1/recording` | `get_recording` | 녹화 상태, 마지막 저장 결과, 녹화 폴더 |
| POST | `/v1/recording/start` | `start_recording` | `{"name"?, "actors"?, "fps"?}`. 이름을 비우면 씬 이름과 시각, 액터를 비우면 켜진 액터 전부, fps 기본은 설정값. 재생 중이면 `409 BUSY` |
| POST | `/v1/recording/stop` | `stop_recording` | 멈추고 저장. `{"saved": {folder, files, errors}}`. 긴 테이크는 압축이 끝날 때까지 응답이 늦게 오지만 그동안 송출은 계속됨 |
| GET | `/v1/takes` | `list_takes` | 녹화 폴더의 테이크(멀티트랙 `.orvs`, 단일 `.orv`, 복구된 `.orv.raw`) |
| POST | `/v1/takes/export` | `export_take` | `{"take", "format"?: "bvh"\|"fbx"\|"anim", "character"?, "mesh_path"?}`. 파일은 테이크 옆에 생깁니다 |
| GET | `/v1/playback` | `get_playback` | 재생 상태(위치, 길이, 속도, 반복, 트랙) 또는 `null` |
| POST | `/v1/playback/start` | `start_playback` | `{"take", "loop"?, "speed"?}`. 녹화 중이면 `409 BUSY` |
| POST | `/v1/playback/stop` | `stop_playback` | |
| POST | `/v1/playback/pause` | `pause_playback` | |
| POST | `/v1/playback/resume` | `resume_playback` | |
| POST | `/v1/playback/seek` | `seek_playback` | `{"ms"}` |
| POST | `/v1/playback/speed` | `set_playback_speed` | `{"speed"}` 0.1~4 |
| POST | `/v1/playback/loop` | `set_playback_loop` | `{"on", "start_ms"?, "end_ms"?}` |
| POST | `/v1/playback/mute` | `mute_track` | `{"track", "muted"}` 멀티트랙에서 트랙 하나 |
| POST | `/v1/playback/fx` | `set_playback_fx` | `{"fx": {...}}` 스무딩, 노이즈 제거, 스텝 |

`take`는 테이크 이름(`api_take`)이나 녹화 폴더 안의 경로(상대 또는 절대)를 받습니다. 녹화 폴더 밖의 파일은 `400 INVALID_PATH`.

### 로그, 진단

| 메서드 | 경로 | 도구 | 설명 |
|---|---|---|---|
| GET | `/v1/logs` | `get_logs` | 화면 로그(최근 5000줄). `?since=<seq>&limit=200&level=warn`. 응답의 `last_seq`로 이어 받기 |
| DELETE | `/v1/logs` | `clear_logs` | 화면 로그 비우기(파일은 그대로) |
| GET | `/v1/diag/logs` | `tail_log_file` | `logs/orvit.log` 끝부분. `?tail=200&grep=chingmu&previous=true` |
| GET | `/v1/diag/summary` | `get_diag_summary` | 버전, 계정, 씬, 소스, 출력, 녹화, API 상태, 경로, 최근 경고 10줄 |
| POST | `/v1/diag/self-test` | `run_self_test` | 설정 파일, 씬 파일, 씬 문제, 손가락 모델, 출력 주소, 소스 오류, 토큰 파일, VMC 루프백(빈 포트에 테스트 신호를 보내고 받음) |
| POST | `/v1/diag/vmc-capture` | `capture_vmc` | `{"port", "seconds"?}` 그 UDP 포트에 들어오는 VMC를 0.2~30초 받아 분석(모니터 화면과 같은 값). 받는 앱이 포트를 잡고 있으면 `409 PORT_IN_USE` |

### 이벤트 스트림

`GET /v1/events?topics=state,log,sources&interval_ms=250&fields=actors,recording` (Server-Sent Events, MCP 도구 아님)

- `state`: `/v1/state`와 같은 내용을 `interval_ms`(50~10000, 기본 250)마다. 씬이 없으면 바뀌는 순간에 `{"scene_open": false}` 한 번.
- `log`: 새 로그 줄마다 한 번.
- `sources`: 소스 상태가 바뀔 때.
- 15초마다 `: ping`. 동시에 8개까지.

## 원격 명령 (CLI)

실행 중인 앱에 붙는 명령입니다. 주소는 `--url` > `ORVIT_API_URL` > 데이터 폴더 `settings.json`의 `api.port` > 9989, 토큰은 `--token` > `ORVIT_API_TOKEN` > `ORVIT_API_TOKEN_FILE` > 데이터 폴더의 `agent-api.token` 순서로 찾습니다. 데이터 폴더를 옮겼으면 `--data-dir`도 같이 줍니다. `--json`을 붙이면 응답 봉투를 그대로 출력합니다. 종료 코드는 성공 0, API 오류 1, 연결 실패 2.

```text
orvit health                              응답 확인 (토큰 불필요)
orvit status                              씬, 출력, 소스, 액터별 수신률, 녹화, 재생
orvit info                                버전, 데이터 폴더, API 정보
orvit scenes [list]                       씬 목록 (* 열린 씬)
orvit scenes current|create|open|close|rename|duplicate|delete ...
orvit actors [list]                       액터와 수신률
orvit actors get <id>
orvit actors set <id> [--name] [--enabled on|off] [--port] [--host] [--body chingmu:1|none]
                      [--face <id>|none] [--fingers <id>|none] [--model <파일>]
                      [--finger-amp] [--thumb-amp <x>|none] [--face-amp] [--allow-conflict]
orvit actors rm <id>
orvit sources [list] | reconnect <key>
orvit settings [get [항목]] | set '<JSON patch>'|@파일|- [--revision]
orvit output pause|resume
orvit record [status] | start [--name] [--actors 0,2] [--fps] | stop
orvit takes [list] | export <테이크> [--format bvh|fbx|anim] [--character x.fbx] [--mesh-path Body/Face]
orvit play <테이크> [--loop] [--speed 1.5]
orvit stop                                재생 정지
orvit playback [status] | pause | resume | seek <ms> | speed <x> | loop on|off [--from ms --to ms] | mute <트랙> on|off
orvit logs [--since N] [--limit N] [--level warn] [-f] [--clear]
orvit events [--topics state,log,sources] [--interval ms]
orvit metrics
orvit diag summary | self-test | capture --port 39539 [--seconds 2] | log-file [--tail N] [--grep x] [--previous]
orvit models
orvit request <METHOD> <경로> [--body JSON|@파일|-]     아무 API나
orvit openapi
orvit mcp                                 MCP 서버
```

예:

```text
orvit scenes open "라이브 방송"
orvit actors set 1 --name 미오 --body chingmu:2 --port 39540
orvit settings set '{"output":{"target_host":"192.168.0.12"}}'
orvit record start --name 0412_opening
orvit record stop
orvit takes export 0412_opening --format fbx --character D:/models/haru.fbx
orvit logs -f --level warn
```

curl로 직접 부를 때:

```text
curl -H "Authorization: Bearer <토큰>" "http://127.0.0.1:9989/v1/state?fields=scene,recording"
curl -X POST -H "Authorization: Bearer <토큰>" -H "Content-Type: application/json" -d "{\"paused\":true}" http://127.0.0.1:9989/v1/output/pause
```

## MCP 서버

`orvit mcp`는 MCP(JSON-RPC 2.0, stdin/stdout 줄 단위)를 말하는 서버입니다. 도구는 위 표의 "도구" 열(46개)이고, 호출하면 실행 중인 앱의 로컬 API로 넘깁니다. 앱이 꺼져 있어도 `initialize`와 `tools/list`는 되고, 도구 호출은 `API_UNAVAILABLE` 오류 결과(`isError: true`)를 돌려줍니다. 지원하는 메서드는 `initialize`, `ping`, `tools/list`, `tools/call`(프로토콜 2025-06-18, 2025-03-26, 2024-11-05).

가장 쉬운 방법은 설정 > AI 에이전트에서 쓰는 앱 옆의 연결을 누르는 것입니다. 명령줄로는 `orvit connect`로 목록을 보고 `orvit connect codex`처럼 넣습니다. Claude Code는 `claude mcp add`로, 나머지(Claude Desktop, Codex, Cursor, VS Code, Windsurf, Gemini CLI, Zed, LM Studio)는 각 앱의 설정 파일에 orvit 항목만 넣고, 고치기 전 파일은 `.orvit.bak`으로 남깁니다. 토큰은 넣지 않습니다. MCP 서버가 실행될 때 데이터 폴더의 토큰 파일을 읽습니다.

토큰은 `orv_7K2M-9QXD-4HPT-WN8C-3RFA-J6ZB`처럼 생겼고(Crockford base32 24자), 설정 > 로컬 API에서 보기, 복사, 새로 만들기를 할 수 있습니다. 설정 > 로컬 API의 "터미널에서 orvit 쓰기"를 켜면 사용자 PATH에 앱 폴더가 들어가서 새 터미널에서 `orvit` 명령을 바로 쓸 수 있습니다.

직접 넣을 때의 설정 예(`docs/mcp-config.example.json`):

```json
{
  "mcpServers": {
    "orvit": {
      "command": "C:/Program Files/Orvit Protocol/orvit.exe",
      "args": ["mcp"],
      "env": { "ORVIT_API_URL": "http://127.0.0.1:9989" }
    }
  }
}
```

- `command`는 실제 `orvit.exe` 경로로 바꿉니다. 토큰은 데이터 폴더에서 알아서 읽으므로 설정에 넣지 않습니다. 포터블이나 `--data-dir`을 쓰면 `"args": ["mcp", "--data-dir", "D:/orvit-data"]`처럼 같이 줍니다.
- 표준 출력은 JSON-RPC 전용입니다. 오류 안내는 표준 오류로만 나갑니다.
- 도구 결과는 응답 봉투 그대로(`structuredContent`, 같은 내용의 `text`)이고, `ok:false`면 `isError: true`입니다.
- 녹화 정지나 VMC 캡처처럼 오래 걸리는 호출은 따로 돌아서 그동안 `ping`에 바로 답합니다.

## 예전 API와 다른 점

예전 앱(`src/api`)의 엔드포인트를 새 앱의 구조(런타임, 엔진 명령, 텔레메트리)에 맞춰 다시 정했습니다. 응답 봉투, 토큰 파일, Host/Origin 검사, 9989 포트는 같습니다.

**이름이나 모양이 바뀐 것**

| 예전 | 지금 |
|---|---|
| `GET /v1/state` (라우터 스냅샷) | `GET /v1/state` (텔레메트리, `fields` 필터 유지) |
| `GET/PATCH /v1/config` (휘발 설정: 출력 일시정지, 미러, 대상 IP, 액터 활성) | 일시정지는 `POST /v1/output/pause`, 미러와 대상 IP는 설정(`PATCH /v1/settings`), 액터 활성은 `PUT /v1/actors/{id}`의 `enabled` |
| `GET/PATCH /v1/devices/{body,face,fingers,props,vrchat}` | 설정 한 문서로 합침: `PATCH /v1/settings`의 `chingmu`, `optitrack`, `vicon`, `vmc_in`, `face`, `fingers`, `props`, `vrchat` |
| `PUT /v1/scenes/current/mapping` | `PUT /v1/scenes/current` |
| `POST /v1/scenes/{name}/rename` `{name, revision}` | `{new_name}`. 열린 씬은 이름을 바꿀 수 없음 |
| 액터 `vmcPort`, `vmcPortsExtra`, `vmcEnabled`, `fingerAmplify` 등 | 씬 파일의 액터 필드 그대로(`outputs`, `enabled`, `finger_amplify` ...) |
| `GET /v1/backend`, `POST /v1/router/restart` | `GET /v1/sources`, `POST /v1/sources/{key}/reconnect` |
| `/v1/recordings/start`, `/v1/recordings/{sessionId}/stop` | `/v1/recording/start`, `/v1/recording/stop`. 녹화와 재생은 화면과 함께 쓰는 하나뿐이라 sessionId(`NOT_OWNER`)를 없앴습니다 |
| `GET /v1/recordings` (파일 목록) | `GET /v1/takes` (화면의 테이크 목록과 같음) |
| `/v1/playback/*`(단일 `.orv`) + `/v1/multitrack/*`(`.orvs`) | `/v1/playback/*` 하나로. 플레이어가 둘 다 재생합니다. 재생 포트 지정(`vmcPort`)은 없고 씬의 액터나 매니페스트의 포트로 보냅니다 |
| `POST /v1/jobs` (BVH/FBX/anim 내보내기, 진단을 비동기 작업으로) | `POST /v1/takes/export`, `/v1/diag/*`가 바로 끝까지 실행하고 답합니다(연결마다 스레드라 다른 요청을 막지 않음) |
| `/v1/receiver/*` (API 세션 VMC 수신기) | `POST /v1/diag/vmc-capture` (정해진 시간만 받고 분석) |
| `GET /v1/logs?source=body\|face` | `GET /v1/logs?since&level` (앱 로그 하나) |
| SSE topic `backend` | `sources` |
| MCP: Node 스크립트 `scripts/orvit-mcp.js`, 도구 인자 `{params, query, body}` | `orvit mcp`, 도구 인자는 평평한 객체 |

**뺀 것과 이유**

| 예전 | 이유 |
|---|---|
| `POST /v1/backend/sync`, `/v1/backend/force-sync` | Electron 워커 프로세스와 설정을 맞추는 기능. 지금은 설정을 바꾸면 런타임이 바로 소스를 맞춥니다 |
| `POST /v1/backend/tracker-scan` | 따로 켜는 스캔 모드가 없습니다. 발견한 리지드바디는 항상 `/v1/state`의 `discovered`에 있습니다 |
| `POST /v1/metrics/vmc/reset`, 메인 프로세스 메모리 | 엔진 카운터는 누적값이고, 메모리 감시는 OOM 가드(Electron 워커 구조) 때문에 있던 것 |
| `GET /v1/diag/config-compare` | 개발 실행 폴더와 userData의 설정 JSON 5개를 비교하던 것. 지금은 데이터 폴더 하나, 설정 파일 하나입니다 |
| `POST /v1/diag/vrpn-probe` | CMVrpn.dll을 별도 프로세스로 띄워 보던 것. ChingMu 연결 상태는 `/v1/sources`에 있습니다 |
| `POST /v1/diag/osc-input-monitor` | Electron의 diagTap 훅. 입력별 수신률은 `/v1/state`(`subject_hz`, `face_hz`, `gloves`)에 있습니다 |
| `GET /v1/diag/ports` | 예전 OS 포트 목록 조회. 포트 문제는 소스 상태 오류와 `capture_vmc`의 `PORT_IN_USE`로 보입니다 |
| `PATCH /v1/recordings/manifest`, `GET /v1/recordings/curves` | 새 앱에 매니페스트 편집 기능이 없고, 커브는 화면 전용 명령(`take_curves`)입니다 |
| `GET /v1/jobs*`, `POST /v1/jobs/{id}/cancel` | 작업 큐가 없어졌습니다(위 참고) |
| `ORV_AGENT_API_PORT`, `ORV_AGENT_API_DISABLED`, `agent-api.json` | 설정의 `api.port`, `api.enabled`로 옮겼습니다. 예전 설정 가져오기는 `agent-api.json`을 옮기지 않습니다 |
| 라이선스 게이트(`LICENSE_GATE`) | 새 앱은 씬을 열 때만 라이선스를 봅니다. API로 씬을 열 때도 같은 확인을 합니다(`403 LICENSE_REQUIRED`). headless도 확인합니다 |
| MCP resources(`orvit://state` 등), `runDiagnostic` | 같은 내용을 도구(`get_state`, `run_self_test`, `capture_vmc`)로 부릅니다 |
