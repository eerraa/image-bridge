# Connecting your own image tool

There are two ways to add a provider that is not an OpenAI-compatible server.

| | Handoff | Command |
| --- | --- | --- |
| Who calls the image tool | The agent that is running the skill | A local program |
| Use it for | Tools that only exist inside an agent session, such as built-in or MCP tools | Anything you can start from a terminal |
| You write | One sentence of instructions | A small program or script |

## Handoff

```text
image-bridge provider add studio --kind handoff --enable --instructions "If the MCP tool studio.create_image is available, call it once with the request below."
```

When the chain reaches this provider, `image-bridge` ends with exit code 10 and prints the request
and the command to run next. The agent calls its tool and saves the file with
`image-bridge import`, which checks the file type and protects existing files. The presets
`antigravity` and `claude` are handoffs with prepared instructions.

`image-bridge` cannot see whether the agent has such a tool. If it does not, the agent repeats the
command with `--skip`.

## Command

```text
image-bridge provider add my-tool --kind command --enable -- /absolute/path/to/program --flag
```

The program is a name on `PATH` or an absolute path. It is started directly, without a shell. Use
absolute paths for script files too. Change the time limit (300 seconds) with
`provider set my-tool --timeout-secs 600`.

Start from a template:

- [examples/adapters/template.sh](../examples/adapters/template.sh) for macOS and Linux
- [examples/adapters/template.ps1](../examples/adapters/template.ps1) for Windows
- [src/adapters/antigravity.rs](../src/adapters/antigravity.rs), a complete adapter in Rust

### Request

One UTF-8 JSON object on standard input:

```json
{
  "protocol": "image-bridge.adapter/1",
  "request_id": "0123456789ab",
  "operation": "edit",
  "prompt": "Make the sky overcast",
  "options": { "n": 1, "output_format": "png", "size": "1536x1024" },
  "inputs": ["/tmp/image-bridge-x/input/image-1.png"],
  "mask": null,
  "output_dir": "/tmp/image-bridge-x/output"
}
```

- `operation` is `generate` or `edit`.
- `options` always has `n` and `output_format`. `size`, `quality`, `background` and
  `output_compression` appear only if the user set them.
- `inputs` and `mask` are copies in a temporary folder that is deleted afterwards.
- `IMAGE_BRIDGE_OUTPUT_DIR` and `IMAGE_BRIDGE_TIMEOUT_SECS` are set as environment variables.
- `IMAGE_BRIDGE_HOME` is passed on to built-in adapters only.
- `IMAGE_BRIDGE_ADAPTER=1` is set too. While it is, `image-bridge generate` and `edit` refuse to run,
  so an agent that you start cannot call this skill in a loop. Pass it on.

### Response

One JSON object on standard output, as the whole output or as its last line. Log to standard error.

```json
{ "protocol": "image-bridge.adapter/1", "status": "ok", "images": ["result.png"], "model": "optional name", "warnings": [] }
```

Write PNG, JPEG or WebP files to `output_dir` and list them relative to it. Files elsewhere are
ignored, and damaged images are not used. `model` and `warnings` are optional.

```json
{ "protocol": "image-bridge.adapter/1", "status": "error", "code": "unavailable", "message": "not signed in" }
```

| `code` | Meaning | What happens next |
| --- | --- | --- |
| `unavailable` | You are certain that nothing was submitted | The next provider runs |
| `refused` | The service declined the content | Everything stops |
| `invalid_request` | The service rejected the parameters | Everything stops |
| `uncertain` | It may have been processed or billed | Everything stops, and an identical request is blocked |

A crash, a timeout or an unreadable response counts as `uncertain`. Report `unavailable` only for
problems found **before** the service was called. Otherwise the user may pay twice. Images that are
in `output_dir` after an uncertain result are kept, and the message says where.

### What a program can see

It gets the prompt, the input images and a short list of system variables such as `PATH` and
`HOME`. API keys and all other variables are withheld. If your program needs one, name it:

```text
image-bridge provider set my-tool --pass-env MY_TOOL_TOKEN
```

It still runs with your user account and can read your files, so only add programs you trust.

### Rules for adapters

- Call the service once per request. No retries.
- Pass a refusal on as `refused`. Do not rephrase the prompt.
- Send the prompt and images only to the service the user expects.

## Trying it for free

```text
image-bridge provider add test --preset mock --enable
image-bridge generate --provider test --prompt "anything" --out test.png
image-bridge provider remove test
```

To simulate failures, add the mock with a flag:
`--kind command -- @self adapter mock --fail unavailable`. The other values are `refused`,
`invalid-request` and `uncertain`. `@self` stands for the image-bridge program.

From a source checkout, `cargo run --example mock_openai -- 8099` starts a local stand-in for the
OpenAI Images API.
