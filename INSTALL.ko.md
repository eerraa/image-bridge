[English](INSTALL.md) | **한국어**

# image-bridge 설치하기

[에이전트에게 맡길](README.ko.md#에이전트에게-맡기기) 수도 있습니다.

## 1. 내려받기

[최신 릴리스](https://github.com/eerraa/image-bridge/releases/latest)에서 컴퓨터에 맞는 파일을 받습니다.

| 컴퓨터 | 파일 |
| --- | --- |
| Windows | [image-bridge-x86_64-pc-windows-msvc.zip](https://github.com/eerraa/image-bridge/releases/latest/download/image-bridge-x86_64-pc-windows-msvc.zip) |
| Windows (Arm) | [image-bridge-aarch64-pc-windows-msvc.zip](https://github.com/eerraa/image-bridge/releases/latest/download/image-bridge-aarch64-pc-windows-msvc.zip) |
| Mac (Apple 실리콘) | 이 버전에는 미리 만든 파일이 없습니다. [소스에서 빌드](CONTRIBUTING.md#build-and-test)하세요(영문) |
| Mac (Intel) | `image-bridge-x86_64-apple-darwin.tar.gz` |
| Linux x64, glibc 2.35 이상 | `image-bridge-x86_64-unknown-linux-gnu.tar.gz` |
| Linux Arm64, glibc 2.35 이상 | `image-bridge-aarch64-unknown-linux-gnu.tar.gz` |

Mac과 Linux에서는 터미널에서 받아 압축을 푸세요. Apple 서명이 없는 프로그램이라, 브라우저로 받으면 macOS가 실행을 막습니다.

```sh
name=image-bridge-x86_64-unknown-linux-gnu   # 위 표의 이름에서 .tar.gz를 뺀 것
curl -fsSL https://github.com/eerraa/image-bridge/releases/latest/download/$name.tar.gz | tar -xz
cd $name
```

Windows에서는 ZIP의 압축을 풀고 그 안의 `image-bridge-...` 폴더에서 터미널을 여세요.

다른 시스템에서는 [소스에서 빌드](CONTRIBUTING.md#build-and-test)합니다(영문).

## 2. 설치

쓰는 에이전트를 적습니다. `codex`, `claude`, `antigravity`, `pi` 중에서 고르세요.

```powershell
# Windows
.\image-bridge.exe install --agent codex --agent claude
```

```sh
# macOS, Linux
./image-bridge install --agent codex --agent claude
```

**확인:** 프로그램과 스킬이 설치된 위치가 출력됩니다. 내려받은 파일은 이제 지워도 됩니다.

Codex용으로 설치하면 Codex의 내장 `imagegen` 스킬을 함께 끕니다. 켜져 있으면 Codex가 거의 항상 그쪽을 고르기 때문입니다. 그대로 두려면 `--codex-imagegen keep`을 붙이고, 요청할 때 `$image-bridge`를 적으세요.

다음 단계에서 `image-bridge`를 찾을 수 없다고 나오면 출력된 전체 경로로 실행하세요.

## 3. 연결

```text
image-bridge setup
```

컴퓨터에서 찾은 것을 보여 주고 두 가지를 묻습니다.

1. **GPT 이미지를 어디서 만들지.** Codex를 이미 별도 서버나 프록시로 쓰고 있다면 그 연결을 고르세요. 키가 필요 없지만 그 서버가 Images API를 지원해야 합니다. Codex에 ChatGPT 계정으로 직접 로그인한 상태는 쓸 수 없습니다. 그 밖에는 OpenAI나 다른 호환 서버를 고릅니다.
2. **GPT를 쓸 수 없을 때 나노바나나로 대신할지.** 대신한다면 어떤 Antigravity 계정을 쓸지도 고릅니다. [폴백 계정](#폴백-계정)을 참고하세요.

키가 필요한 서버를 골랐다면 이어서 입력합니다. 입력한 내용은 화면에 보이지 않습니다.

```text
image-bridge key set
```

키가 없다면 [platform.openai.com](https://platform.openai.com/api-keys)에서 만드세요. API 요금은 ChatGPT 구독과 별개라서 계정에 크레딧이나 결제 수단이 있어야 합니다. 나노바나나만 쓰려면 설정에서 계정을 고른 뒤 `image-bridge provider disable gpt`를 실행하세요.

OpenAI를 쓰고 `OPENAI_API_KEY` 환경변수가 있으면 건너뛰어도 됩니다. 선택을 바꾸려면 언제든 `image-bridge setup`을 다시 실행하세요.

## 4. 확인

```text
image-bridge doctor --connect
```

무료입니다. **확인:** `program`, `skill`, `provider gpt`, `provider gpt connection` 줄이 `[ok]`로 시작하면 됩니다. 폴백을 켰다면 `provider antigravity accounts` 줄도 보세요. 나노바나나만 쓴다면 이 줄이 중요하고, `provider gpt`에는 `disabled`라고 나옵니다. `[warn]`으로 시작하는 줄에는 무엇이 부족한지 적혀 있습니다.

에이전트에서 새 세션을 열고 “새벽녘 고요한 항구를 가로로 넓게 그려서 hero.png로 저장해 줘”라고 말해 보세요. 직접 실행해도 됩니다.

```text
image-bridge generate --prompt "새벽녘 고요한 항구" --out hero.png --size 1536x1024
image-bridge edit --image hero.png --prompt "옅은 안개를 더해 줘" --out hero-fog.png
```

이미지마다 요금이 듭니다. `--dry-run`을 붙이면 무료로 계획만 봅니다.

## 업데이트

1단계처럼 새 버전을 내려받습니다. 그 폴더에서 에이전트는 적지 않고 Windows에서는 `.\image-bridge.exe install`, macOS와 Linux에서는 `./image-bridge install`을 실행합니다. 이미 설치된 프로그램은 스스로 업데이트하지 못합니다. 전에 설치한 곳을 모두 업데이트하고 설정과 키는 그대로 둡니다.

## 제거

```text
image-bridge uninstall           프로그램과 스킬. 설치할 때 끈 Codex의 imagegen도 다시 켭니다
image-bridge uninstall --purge   설정, 저장된 키, 결과를 모르는 요청의 기록, `account login`으로 만든 로그인까지
```

## 폴백 계정

`image-bridge setup`은 아래의 Antigravity 로그인을 찾습니다. 이미지를 만드는 것은 Antigravity CLI(`agy`)이므로 이 프로그램이 설치되어 있어야 합니다.

| 로그인한 곳 | 찾는 대상 |
| --- | --- |
| Antigravity CLI | 평소 쓰는 로그인과, SSH 세션에서 따로 쓰는 로그인 |
| T3 Code | T3 Code에 추가한 모든 Antigravity 계정 |
| Paseo | Paseo가 쓰는 `agy` 로그인과, `agy`를 다른 폴더로 연결한 제공자 항목 |

아무것도 찾지 못해도 괜찮습니다. 폴백이 없어도 GPT 이미지는 그대로 쓸 수 있습니다. 폴백을 쓰려면 `agy login`을 실행하거나 T3 Code나 Paseo에서 로그인한 뒤 설정을 다시 하세요. 다른 컴퓨터나 WSL 안의 로그인은 찾지 못하므로 그쪽에 따로 설치해야 합니다. 다른 곳에 로그인되지 않은 계정은 이렇게 추가합니다.

```text
image-bridge account add second             이름은 영문 소문자, 숫자, -만
image-bridge account login second           브라우저가 열립니다
image-bridge account check                  계정별 잔여량과 사용 순서. 무료
```

그다음 `image-bridge setup`에서 쓸 계정을 고릅니다.

이미지를 만들 때마다 초기화까지 남은 시간에 비해 주간 사용량이 많이 남은 계정부터 써서, 못 쓰고 소멸되는 양을 줄입니다. 한도에 가까운 계정은 뒤로 미루고, 다 썼거나 로그인되지 않은 계정은 뺍니다. 계정이 한도에 걸렸고 이미지가 만들어지지 않았으면 다음 계정으로 넘어가고, 걸린 계정은 한 시간 쉽니다.

본인 계정만 쓰세요. Antigravity 약관은 여러 사람이 사용량을 나눠 쓰거나 모아 쓰는 것을 허용하지 않습니다.

이미지 모델은 Antigravity가 정하며 결과에 이름이 표시됩니다(2026년 12월 29일에는 `gemini-nano-banana-3`). `--quality`는 적용되지 않고 `--mask`는 지원하지 않습니다.

## 서버와 모델

```text
image-bridge provider set gpt --base-url https://proxy.example/v1
image-bridge provider set gpt --model gpt-image-2.6-flare
```

- 기본값인 `gpt-image-2.6-sunburst`는 세밀한 이미지와 편집에, `gpt-image-2.6-flare`는 속도에 맞춘 모델입니다. `gpt-image-2`는 OpenAI가 2027년 2월 10일에 종료하므로 피하세요([지원 중단 목록](https://developers.openai.com/api/docs/deprecations), 2026년 12월 28일 확인).
- 내 컴퓨터 안의 주소는 `http`도 되지만 그 밖의 주소는 `https`여야 합니다. 다른 컴퓨터에 있는 내 프록시를 쓰려면 [CLIProxyAPI](docs/cliproxyapi.md#from-another-computer) 문서(영문)를 참고하세요.
- 키는 서버별로 저장하므로 서버를 바꾼 뒤에는 `image-bridge key set`을 실행하세요. 한 서버의 키가 다른 서버로 전송되지 않습니다.
- 프록시가 모델이나 크기를 받아 놓고 실제로는 다른 것을 쓸 수 있습니다. 응답에 그렇게 나오면 경고로 알려 줍니다. ChatGPT 로그인을 연결한 CLIProxyAPI가 그렇습니다. [CLIProxyAPI](docs/cliproxyapi.md) 문서(영문)를 참고하세요.

## 키나 계정이 바뀌었을 때

`image-bridge doctor --connect`는 서버가 모델을 계속 제공하는지, 지금 쓸 수 있는 Antigravity 계정이 몇 개인지 무료로 보여 줍니다. 에이전트에게 “API 키를 하나 지웠는데 image-bridge가 계속 되는지 봐 줘”라고 해도 됩니다.

| 바뀐 것 | 할 일 |
| --- | --- |
| 여기에 입력한 키를 새 키로 교체 | `image-bridge key set`을 다시 실행합니다. 새 키가 예전 키를 대신합니다 |
| 프록시에서 키를 추가하거나 삭제 | 보통은 할 일이 없습니다. CLIProxyAPI에 새로 넣은 키는 [이미지 모델만 쓰도록 제한](docs/cliproxyapi.md#several-keys-and-keys-that-come-and-go)하세요(영문). 그러지 않으면 대화에도 쓰입니다 |
| 그 모델의 마지막 키를 삭제 | 키를 다시 넣거나 다른 모델을 고릅니다. 그동안은 켜 둔 폴백이 이미지를 만듭니다 |
| 계정에서 로그아웃했거나 새 계정에 로그인 | `image-bridge setup`에서 다시 고릅니다 |
| 폴백이 더 필요 없음 | `image-bridge setup --antigravity none` |

## 다른 폴백

보통은 `setup`으로 충분합니다. 제공자와 순서를 직접 관리할 수도 있습니다.

```text
image-bridge provider list
image-bridge provider add backup --preset openai --base-url https://other.example/v1 --enable
image-bridge provider move backup 1
image-bridge provider disable backup
image-bridge provider remove backup
```

| 프리셋 | 작동 방식 |
| --- | --- |
| `openai` | 다른 OpenAI 호환 서버 |
| `antigravity-cli` | `agy`로 나노바나나를 사용. `setup`이 켜는 것이 이것입니다 |
| `antigravity` | Antigravity 안의 에이전트가 자기 세션의 이미지 도구를 사용 |
| `claude` | Claude가 사용자가 연결한 이미지 도구(예: MCP)를 사용. Claude Code에는 내장 도구가 없습니다 |
| `mock` | 오프라인에서 자리표시 이미지를 저장. 순서를 시험할 때 씁니다 |

폴백은 요청이 처리되지 않은 것이 확실할 때만 씁니다. 서버에 연결하지 못했거나, 키가 없거나, 서버가 401·404·429로 답했거나, 그 모델이 없다고 했거나, 지출 한도에 걸렸다고 답했거나, CLIProxyAPI에 쓸 수 있는 계정이 없는 경우입니다. 401·404·429 응답이라도 안전 검사나 콘텐츠 정책을 언급하면 폴백으로 넘기지 않고 멈춥니다. **알려진 한계:** 서버가 거부 코드 없이 흔치 않은 문구로만 거부하면 알아보지 못하고 폴백에 요청을 넘길 수 있습니다.

## 알아 두면 좋은 점

- 요금이 나간 이미지를 저장하지 못하면 복구 폴더에 보관하고 위치를 알려 줍니다.
- 데스크톱이 없는 Linux에는 자격 증명 저장소가 없을 수 있습니다. 그럴 때는 환경변수를 쓰세요: `image-bridge provider set gpt --api-key-env MY_KEY_VARIABLE`
- Apple 서명이 없어서 macOS가 업데이트 후 키체인 접근을 다시 물을 수 있습니다.
- 설정은 Windows에서는 `%APPDATA%\image-bridge`, 그 밖에는 `~/.config/image-bridge`에 있습니다.
- `~/.codex/config.toml`에 추가되어 `imagegen`을 끄는 항목은 다음과 같습니다.

  ```toml
  [[skills.config]]
  path = "/전체/경로/.codex/skills/.system/imagegen/SKILL.md"
  enabled = false
  ```
