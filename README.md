# immich-face-sync

A sidecar container that keeps Immich albums filled with photos of chosen people, using the Immich API.
It's a static Rust binary on a `scratch` image (about 3 MB). It doesn't download or copy any files; albums only point at photos already in your library.

- `match = "any"`: photos containing **at least one** of the listed people
- `match = "all"`: photos containing **all** of the listed people together
- Each job uses its own API key, so you can sync faces from several Immich users.

The album is found by name, including albums shared with you, and created if it doesn't exist.
New matching photos are added on every run. With `prune = true`, photos that no longer match are removed from the album (never from your library).

## Setup
1. In Immich, go to Account Settings → API Keys and create a key for each user (it needs `person.read`, `asset.read`, `album.read`, `album.create`, `albumAsset.create` and `albumAsset.delete`; or use "all").
2. `cp config.example.toml config.toml` and edit it.
3. Add the service from `docker-compose.example.yml` to your Immich compose file, then run `docker compose up -d immich-face-sync`.

Logs print one line per job per run: `Family: 120 matching, +3 -1`.

**Several users, one album:** an album belongs to the user whose key created it. To fill it with another user's faces too, share the album with that user as an *editor*, then give their job the same `album` name.

## Credits
Inspired by [romainrbr/immich-face-to-album](https://github.com/romainrbr/immich-face-to-album).
