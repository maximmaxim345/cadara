# Use the official Rust Alpine (musl) image, pinned by the operator.
ARG RUST_ALPINE_SHA256
FROM rust@sha256:${RUST_ALPINE_SHA256} AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
RUN cargo build --locked --release -p signaling --features program --bin cadara-signaling

FROM scratch
COPY --from=build /src/target/release/cadara-signaling /cadara-signaling
USER 65532:65532
# Fail the image build if the binary still needs a loader or a library.
RUN ["/cadara-signaling", "--help"]
ENTRYPOINT ["/cadara-signaling"]
