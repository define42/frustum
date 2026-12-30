ARG NODE_IMAGE=node:24-bookworm-slim
ARG RUST_IMAGE=rust:1-slim-bookworm

FROM ${NODE_IMAGE} AS viewer-deps
WORKDIR /build
COPY package.json package-lock.json ./
RUN npm ci --ignore-scripts --no-audit --no-fund

FROM ${RUST_IMAGE} AS build
WORKDIR /build
COPY --from=viewer-deps /usr/local/bin/node /usr/local/bin/node
COPY --from=viewer-deps /build/node_modules ./node_modules
COPY . .
RUN rustup target add wasm32-unknown-unknown \
    && cargo build --locked --release -p frustum-server \
    && node examples/world/build.mjs \
    && install -D target/release/frustum-server /out/frustum-server \
    && install -Dm0644 -t /out/target/world target/world/index.html target/world/world.frcp \
    && install -Dm0644 examples/world/harbor.json /out/examples/world/harbor.json

FROM debian:bookworm-slim
WORKDIR /app
COPY --from=build /out/ ./
RUN install -d -o 10001 -g 10001 -m 0700 /app/frustum-data
USER 10001:10001
EXPOSE 8080
ENTRYPOINT ["/app/frustum-server", "--bind", "0.0.0.0:8080"]
