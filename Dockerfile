FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY Cargo.toml Cargo.lock* ./
COPY src src
RUN cargo test --release && cargo build --release

FROM scratch
COPY --from=build /src/target/release/immich-face-sync /immich-face-sync
ENTRYPOINT ["/immich-face-sync"]
