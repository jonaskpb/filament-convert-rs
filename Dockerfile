# The site is the same for every CPU, so it is built once on the native platform.
FROM --platform=$BUILDPLATFORM rust:1.99.1-slim-trixie AS build
ARG BUILDARCH
ARG TRUNK_VERSION=0.22.3
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*
RUN set -eu; \
    case "$BUILDARCH" in \
        amd64) arch=x86_64; sum=8c2ace46d7aac385096fee7e6905047a6b449b7917031f2b91e9a1caf437b827 ;; \
        arm64) arch=aarch64; sum=019e6cf750622bdf6c3e56da1d0913ac63cf0a303a532aa46ad9d61c1b9252a0 ;; \
        *) echo "unsupported build platform: $BUILDARCH" >&2; exit 1 ;; \
    esac; \
    curl -fsSL -o /tmp/trunk.tar.gz "https://github.com/trunk-rs/trunk/releases/download/v${TRUNK_VERSION}/trunk-${arch}-unknown-linux-musl.tar.gz"; \
    echo "$sum  /tmp/trunk.tar.gz" | sha256sum -c -; \
    tar -xzf /tmp/trunk.tar.gz -C /usr/local/bin trunk; \
    rm /tmp/trunk.tar.gz
WORKDIR /src
COPY rust-toolchain.toml ./
RUN rustup target add wasm32-unknown-unknown
COPY . .
RUN trunk build --release --locked \
    && cp LICENSE dist/LICENSE.txt \
    && find dist -type f \( -name '*.wasm' -o -name '*.js' -o -name '*.html' \) -exec gzip -9 -k {} +

FROM nginxinc/nginx-unprivileged:1.30-alpine
COPY docker/nginx.conf /etc/nginx/conf.d/default.conf
COPY --from=build /src/dist /usr/share/nginx/html
EXPOSE 8080
