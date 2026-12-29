# Minimal image-bridge adapter for Windows. Copy it and replace the marked part.
# The protocol is described in docs/adapters.md.
#
#   image-bridge provider add my-tool --kind command -- powershell -NoProfile `
#     -ExecutionPolicy Bypass -File C:\absolute\path\template.ps1
$ErrorActionPreference = 'Stop'
$utf8 = New-Object System.Text.UTF8Encoding $false
[Console]::OutputEncoding = $utf8

function Reply($fields) {
    $fields['protocol'] = 'image-bridge.adapter/1'
    [Console]::Out.WriteLine(($fields | ConvertTo-Json -Compress))
}

try {
    # The whole request arrives as one UTF-8 JSON object on standard input.
    $reader = New-Object System.IO.StreamReader([Console]::OpenStandardInput(), $utf8)
    $request = $reader.ReadToEnd() | ConvertFrom-Json
    if (-not $request.prompt) { throw 'no prompt' }
} catch {
    # "unavailable" promises that nothing was submitted, so the next provider may run.
    Reply @{ status = 'error'; code = 'unavailable'; message = "$_" }
    exit 0
}

try {
    # --- Replace from here: call your image tool once and write its file. ----------------
    # Useful fields: $request.prompt, $request.options.size, $request.inputs
    $png = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=='
    $file = Join-Path $request.output_dir 'result.png'
    [System.IO.File]::WriteAllBytes($file, [Convert]::FromBase64String($png))
    # --- Replace up to here. -------------------------------------------------------------
    Reply @{ status = 'ok'; images = @('result.png'); model = 'template' }
} catch {
    # The tool may already have run: "uncertain" stops the chain instead of paying twice.
    Reply @{ status = 'error'; code = 'uncertain'; message = "$_" }
}
