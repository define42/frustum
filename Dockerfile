ARG NODE_IMAGE=node:24-bookworm-slim
ARG RUST_IMAGE=rust:1-slim-bookworm

FROM ${NODE_IMAGE} AS node

FROM node AS studio
WORKDIR /build
COPY package.json package-lock.json ./
RUN npm ci --include=dev --ignore-scripts --no-audit --no-fund
COPY src/ ./src/
COPY web/ ./web/
COPY client/build-studio.mjs ./client/
RUN node client/build-studio.mjs

FROM ${RUST_IMAGE} AS build
WORKDIR /build
COPY --from=node /usr/local/bin/node /usr/local/bin/node
COPY . .
ENV CARGO_PROFILE_DEV_DEBUG=0
RUN rustup target add wasm32-unknown-unknown \
    && cargo build --locked --release -p frustum-server \
    && node client/build.mjs \
    && install -D target/release/frustum-server /out/frustum-server \
    && install -Dm0644 -t /out/target/world target/world/index.html target/world/world.frcp \
    && install -Dm0644 examples/world/harbor.json /out/examples/world/harbor.json \
    && cp -R examples/world/content /out/examples/world/content \
    && chmod -R a+rX /out/examples/world/content

FROM debian:bookworm-slim
WORKDIR /app
# Use the game shader even on CPU-only instances. Limit Mesa worker threads.
RUN apt-get update \
    && apt-get install -y --no-install-recommends libvulkan1 mesa-vulkan-drivers \
    && rm -rf /var/lib/apt/lists/*
ENV FRUSTUM_LIVE_RENDERER=wgpu LP_NUM_THREADS=1
COPY --from=build /out/ ./
COPY --from=studio --chmod=0644 /build/target/world/studio.html ./target/world/studio.html
RUN install -d -o 10001 -g 10001 -m 0700 /app/frustum-data
USER 10001:10001
EXPOSE 8080
ENTRYPOINT ["/app/frustum-server", "--bind", "0.0.0.0:8080"]
