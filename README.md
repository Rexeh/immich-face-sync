# immich-face-sync

A sidecar container that copies Immich photos of chosen people into folders, using the Immich API.
It's a static Rust binary on a `scratch` image (about 3 MB), and uses almost no CPU or memory while idle.

- `match = "any"`: photos containing **at least one** of the listed people
- `match = "all"`: photos containing **all** of the listed people together
- Each job uses its own API key, so you can sync faces from several Immich users.

Files are named `<assetId>_<originalFileName>`. Files that already exist are skipped.
With `prune = true`, any file in the target folder that no longer matches is deleted.

## Setup
1. In Immich, go to Account Settings → API Keys and create a key for each user (it needs `person.read`, `asset.read` and `asset.download`; or use "all").
2. `cp config.example.toml config.toml` and edit it.
3. Add the service from `docker-compose.example.yml` to your Immich compose file, then run `docker compose up -d immich-face-sync`.

Logs print one line per job per run: `/sync/family: 120 assets, +3 -1`.

## Credits
Inspired by [romainrbr/immich-face-to-album](https://github.com/romainrbr/immich-face-to-album), which does the same kind of face matching but adds the photos to an Immich album instead of copying them to a folder.
