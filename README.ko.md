[English](README.md) | **한국어**

# image-bridge

**코딩 에이전트에게 GPT 이미지를 붙여 주는 스킬입니다.** 평소처럼 그림을 부탁하면 에이전트가 만들거나 고쳐서 파일로 저장합니다. GPT를 쓸 수 없을 때는 이미 로그인해 둔 Antigravity 계정으로 Google 나노바나나가 대신하게 할 수 있습니다. Codex, Claude Code, Antigravity, Pi에서 쓸 수 있고 Windows, macOS, Linux를 지원합니다.

**[에이전트에게 설치 맡기기](#에이전트에게-맡기기)** · [직접 설치하기](INSTALL.ko.md) · [최신 릴리스](https://github.com/eerraa/image-bridge/releases/latest)

## 이렇게 말하면 됩니다

| 하는 말 | 일어나는 일 |
| --- | --- |
| “새벽녘 고요한 항구를 가로로 넓게 그려서 assets/hero.png로 저장해 줘.” | 이미지 한 장을 만들어 말한 위치에 저장합니다. |
| “hero.png에 옅은 안개를 더해 줘.” | 고친 사본을 만듭니다. 원본은 그대로 둡니다. |
| “a.png의 제품을 b.png의 탁자 위에 놓아 줘.” | 두 그림을 함께 넣어 하나로 편집합니다. |
| “Antigravity 계정들 얼마나 남았어?” | 고른 계정의 잔여량을 무료로 확인합니다. |
| “image-bridge 설정을 도와줘.” | 찾은 연결과 계정을 보여 주고 이미지를 어디서 만들지 묻습니다. |

스킬 이름은 말하지 않아도 됩니다. 확실히 쓰게 하려면 Codex에서는 `$image-bridge`, Claude Code와 Antigravity에서는 `/image-bridge`, Pi에서는 `/skill:image-bridge`를 붙이세요.

## 이미지를 만드는 곳

1. **GPT 이미지.** 기본 모델은 `gpt-image-2.6-sunburst`입니다. Codex가 이미 쓰는 서버가 Images API를 지원하면 그 연결을 그대로 쓰고, 아니면 OpenAI API 키나 다른 호환 서버를 씁니다.
2. **허락하면 나노바나나.** Antigravity CLI, T3 Code, Paseo에 로그인된 계정을 찾아 보여 주고, 그중 쓸 계정을 직접 고릅니다. 초기화까지 남은 시간에 비해 주간 사용량이 많이 남은 계정부터 쓰고, 다 쓴 계정은 건너뜁니다.

다른 서버나 [직접 만든 프로그램](docs/adapters.md)도 연결할 수 있습니다.

## 내가 정하는 것

- **폴백은 직접 켜기 전까지 꺼져 있습니다.** 켜면 프롬프트와 입력 이미지가 폴백에도 전달됩니다.
- **모르는 사이에 두 번 결제되지 않습니다.** 이미지가 만들어지지 않은 것이 확실할 때만 다음 제공자로 넘어갑니다. 시간 초과가 나면 멈추고 알려 줍니다.
- **거부되면 거기서 끝납니다.** 거부된 프롬프트를 다른 곳에 보내지 않습니다. 다만 서버가 거부 코드 없이 흔치 않은 문구로만 거부하면 [알아보지 못할 수 있습니다](INSTALL.ko.md#다른-폴백).
- **이미지를 못 만들면 이유를 알려 줍니다.** 무엇을 시도했고, 요금이 나갔을 수 있는지, 어떻게 하면 되는지 에이전트가 설명합니다.
- **파일을 지킵니다.** 따로 요청하지 않으면 덮어쓰지 않습니다.
- **키는 대화창에 남지 않습니다.** 본인 터미널에서 입력하고, 운영체제의 자격 증명 저장소에 보관합니다.

## 시작하기

image-bridge는 무료이고 실행 파일 하나로 동작합니다. Python, Node.js, MCP 서버가 필요 없습니다. 이미지 요금이나 사용량은 직접 고른 서버와 계정에서 나갑니다.

### 필요한 것

| 쓰려는 것 | 필요한 것 | 없다면 |
| --- | --- | --- |
| GPT 이미지 | Codex가 이미 쓰고 있고 이미지를 지원하는 서버, 또는 OpenAI API 키 | ChatGPT 구독만으로는 쓸 수 없습니다. OpenAI가 API 요금을 따로 받기 때문입니다. [키를 만들거나](https://platform.openai.com/api-keys) 나노바나나만 쓰세요 |
| 나노바나나(선택) | Antigravity CLI와 로그인된 계정 | 빼도 됩니다. GPT 이미지는 그대로 쓸 수 있습니다 |

미리 준비하지 않아도 됩니다. 에이전트가 컴퓨터를 확인해서 무엇이 없는지 설명하고 선택지를 알려 줍니다.

### 에이전트에게 맡기기

이 컴퓨터에서 명령을 실행할 수 있는 에이전트에게 아래 글을 붙여 넣으세요.

```prompt
https://raw.githubusercontent.com/eerraa/image-bridge/main/INSTALL-AGENT.md
위 문서를 요약본이 아닌 전문으로 읽고, 그대로 따라서 이 컴퓨터의 에이전트들에 image-bridge를 설치하고 설정까지 끝내 줘.
API 키나 로그인이 없으면 왜 필요한지, 어떤 선택지가 있는지 설명해 줘.
끝나면 지금 되는 것과 내가 직접 해야 할 일을 알려 줘.
```

에이전트가 컴퓨터를 살펴보고 한 번만 물어본 뒤 나머지를 마칩니다. 이미 설치했다면 같은 글로 업데이트할 수 있습니다.

### 직접 하기

[image-bridge 설치하기](INSTALL.ko.md)는 내려받기, 설치, 연결, 확인의 네 단계입니다.

## 더 알아보기

| 궁금한 것 | 문서 |
| --- | --- |
| 직접 설치하거나 업데이트하거나 지우려면 | [image-bridge 설치하기](INSTALL.ko.md) |
| 폴백 계정은 어떻게 고르나요 | [폴백 계정](INSTALL.ko.md#폴백-계정) |
| 서버나 모델을 바꾸려면 | [서버와 모델](INSTALL.ko.md#서버와-모델) |
| CLIProxyAPI로 GPT 이미지 2.6을 쓰려면 (다른 컴퓨터에서 쓸 때 포함) | [CLIProxyAPI](docs/cliproxyapi.md) (영문) |
| 내 이미지 도구를 연결하려면 | [어댑터](docs/adapters.md) (영문) |
| 데이터와 키는 어떻게 다루나요 | [보안](SECURITY.md) (영문) |

**에이전트용 문서:** 설치, 설정, 업데이트는 [INSTALL-AGENT.md](https://raw.githubusercontent.com/eerraa/image-bridge/main/INSTALL-AGENT.md), 스킬 사용은 [SKILL.md](skills/image-bridge/SKILL.md), 이 저장소를 고치는 일은 [AGENTS.md](AGENTS.md)에 있습니다.

## 현재 상태

초기 버전입니다. 2026년 12월 29일 기준입니다.

- **Windows에서 실제로 써 봤습니다.** CLIProxyAPI에 등록한 OpenAI API 키로 GPT 이미지 2.6을, Antigravity 계정으로 나노바나나 3을 만들었고, Codex가 스스로 이 스킬을 고르는 것도 확인했습니다.
- **모의 프로그램으로만 시험했습니다.** Antigravity 계정 사이의 전환과 Paseo 계정 찾기입니다. Paseo 계정은 Paseo 문서에 적힌 방식대로 찾습니다.
- **Apple 실리콘 Mac용 파일은 없습니다.** 그 Mac에서는 [소스에서 빌드](CONTRIBUTING.md#build-and-test)해야 합니다(영문).
- **문서에 없는 동작에 기댑니다.** Antigravity는 출력 모드의 이미지 생성과 계정 폴더를 고르는 옵션을 문서로 밝히지 않았습니다. `agy`가 업데이트되면 폴백이 멈출 수 있습니다.

이 프로젝트는 OpenAI, Google, Anthropic과 관련이 없습니다.

[기여하기](CONTRIBUTING.md) · [변경 기록](CHANGELOG.md) · [MIT 라이선스](LICENSE)
