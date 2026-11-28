# Changelog

## 0.3.0

- Aligned 3D output more closely with SkinRenderMC: fractional `definition` scales pixel dimensions without changing framing; legacy hat filler is cleaned up; compact cape and elytra textures are padded without stretching; elytra uses its own pose; and limb depth bias improves layer ordering. Base 3D skin layers still render their original RGB as opaque, regardless of texture alpha.
- Added `emulateGlitchColumn` (`[render].emulate_glitch_column`, default `false`) to reproduce SkinRenderMC's known one-pixel white column at the left edge of combined 3D images. Enable it only if your client already works around that column. At `definition=0.8`, the combined image is `560x536` by default or `561x536` with emulation enabled.
- Outbound profile queries and texture downloads now honor proxy environment variables by default. Set `[network].bypass_http_proxy = true` to retain direct connections. Mojang and LittleSkin also support configurable third-party profile API bases and optional per-provider Bearer tokens.
- Changed the default extra supersampling factor to `1`. The edge-smoothing pass remains enabled; existing explicit supersampling settings still apply.

## 0.2.1

- Relaxed boolean query parsing: `transparent`, `showOuterLayer`, `showName`, and `useCape` now accept case-insensitive `true`/`false`, `1`/`0`, `yes`/`no`, `on`/`off`, `t`/`f`, and `y`/`n`. Defaults are unchanged, and JSON request fields still require JSON booleans.
- Standardized application and framework error responses as JSON with `code`, `message`, and `details`, while preserving the appropriate HTTP status and protocol headers. Clients that previously parsed plain-text framework errors should use the JSON envelope instead.
- Added regression coverage for query aliases, error envelopes, status codes, response headers, and identical PNG output across equivalent inputs.
- Added GHCR Compose deployment examples and clarified container permissions, loopback-only publishing, LAN access, and public deployment requirements.

## 0.2.0

- Added optional Bearer token authentication. Set `[server].auth_token` in `fleece-render.toml` and restart, then send `Authorization: Bearer <token>`. Authentication is off by default; `/health` remains public. Protected responses use `Cache-Control: no-store`. Cross-origin browser preflight is not supported when authentication is enabled; use a same-origin entry point.
- File logging now creates a dated, numbered log on each startup and retains 30 files by default. Set `server.log_max_files` to change the limit. With no log path override, logs are written beside the executable under `logs/`.
- Added an English README and rendered 3D and avatar examples, and improved configuration and deployment documentation.

## 0.1.0

- Adopted the fleece-render name: `fleece-render` executable, `fleece-render-core` and `fleece-render-server` crates, `fleece-render.toml`, `FLEECE_RENDER_*` environment variables, and `X-Fleece-Render-*` response headers. Routes and request fields are unchanged.
- Loopback-only listener and no permissive CORS by default; the Docker container listens on all container interfaces but Compose publishes only to host loopback. Texture and profile downloads are capped while reading.
- Optional Vulkan acceleration for 3D rendering, with the CPU-only build retained as the default.

- CPU rendering of classic and slim Minecraft models, including skin layers, capes, elytra, name tags, and shadows.
- 64×64 layered avatars with transparent or white backgrounds, plus a skin outer-layer toggle for both render styles.
- Front, back, and side-by-side PNG output, with a structured `/api/v1` interface for JSON and PNG responses.
- Mojang and LittleSkin profile lookup, plus URL, local file, Base64, data URL, and raw image input.
- Preserved the original bundled name-tag font and documented its upstream sources.
- HTTP request logging and configurable file logging.
- Windows and Linux build scripts, Docker deployment, and offline and online acceptance tests.
