# Debugging

`zed-noir` exposes a Zed debug adapter named `noir` that launches `nargo dap`.

## Manual Config

Create `.zed/debug.json` in your workspace with a launch config like:

```json
[
  {
    "label": "Debug Noir Project",
    "adapter": "noir",
    "request": "launch",
    "projectFolder": "$ZED_WORKTREE_ROOT/fixtures/semantic"
  }
]
```

Supported Noir launch fields are passed through to `nargo dap`:

- `projectFolder`
- `package`
- `proverName`
- `generateAcir`
- `skipInstrumentation`
- `testName`
- `oracleResolver`

## Local Notes

- The current MVP supports `launch` scenarios only.
- For local development against a patched `nargo`, use a workspace-local `.zed/settings.json` override instead of committing machine-specific paths.
- End-to-end debugging currently depends on upstream DAP compatibility fixes in Noir and Zed.
