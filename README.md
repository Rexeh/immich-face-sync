# immich-face-sync

A sidecar container that keeps Immich albums filled with photos of chosen people, using the Immich API.
It's a static Rust binary on a `scratch` image (about 3 MB). It doesn't download or copy any files; albums only point at photos already in your library.

- `match = "any"`: photos containing **at least one** of the listed people
- `match = "all"`: photos containing **all** of the listed people together
- Each job uses its own API key, so you can sync faces from several Immich users.

The album is found by name, including albums shared with you, and created if it doesn't exist.
New matching photos are added on every run. With `prune = true`, photos that no longer match are removed from the album (never from your library). A job only ever removes photos owned by its own user, so in a shared album it never touches photos other people added.

## Setup
1. In Immich, go to Account Settings → API Keys and create a key for each user (it needs `person.read`, `asset.read`, `album.read`, `album.create`, `albumAsset.create`, plus `albumAsset.delete` and `user.read` if you use `prune`; or use "all").
2. `cp config.example.toml config.toml` and edit it.
3. Add the service from `docker-compose.example.yml` to your Immich compose file, then run `docker compose up -d immich-face-sync`.
   It builds straight from this repo, so you don't need to clone it. Keep `pull_policy: build` if you deploy with Komodo, Portainer or anything else that pulls images first.

Logs print one line per job per run: `Family: 120 matching, +3 -1`.

At startup it waits up to 5 minutes for Immich to answer. If a run fails, it retries after 5 minutes instead of waiting a full `interval`.
With `interval = 0` it runs once and exits non-zero if any job failed, which suits cron.

## Troubleshooting
- **`pull access denied for immich-face-sync`**: your deploy tool tried to pull the image. Add `pull_policy: build` to the service.
- **`Connection refused` on the first run**: Immich wasn't up yet. Use `depends_on` with `condition: service_healthy` as in the example. The sidecar also waits for Immich by itself.
- **`several named 'X', use the id`**: two people (or two albums you can see) share that name. Rename one in Immich, or put the person's id in `people`.
- **`no person named 'X'`**: names are per user. Check **Explore → People** in the account whose API key the job uses.
- **403 when adding photos to a shared album**: the job's user must be an *editor* of the album, not a viewer.

**Several users, one album:** an album belongs to the user whose key created it. To fill it with another user's faces too, share the album with that user as an *editor*, then give their job the same `album` name.

## Credits
Inspired by [romainrbr/immich-face-to-album](https://github.com/romainrbr/immich-face-to-album).
