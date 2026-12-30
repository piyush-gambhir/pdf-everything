# syntax=docker/dockerfile:1

# Two images from one binary, without a base system: `server` listens on PORT, `lambda` answers
# AWS Lambda. Both build for linux/arm64 and linux/amd64 from either.
#
#   docker build --target server -t pdf-maker workers/pdf-maker
#   docker build --target lambda -t pdf-maker-lambda workers/pdf-maker
#
# Both take the one binary of the `build` stage. `--build-arg PROFILE=quick` compiles it much
# faster, for tests.

ARG RUST_IMAGE=rust:1.101.0-alpine3.25@sha256:8d4d01b8a90fa378730b35ca7a07c6dae02c95a3b4ca5e4905807206f26ae997
ARG ALPINE_IMAGE=alpine:3.25.1@sha256:deacde40308b959536d03736c06b3d40e090189155a25fe244ec5c606cf9dc2e
ARG XX_IMAGE=tonistiigi/xx:1.9.0@sha256:c64defb9ed5a91eacb37f96ccc3d4cd72521c4bd18d5442905b95e2226b0e707

FROM --platform=$BUILDPLATFORM ${XX_IMAGE} AS xx

FROM --platform=$BUILDPLATFORM ${RUST_IMAGE} AS build
COPY --from=xx / /
RUN apk add --no-cache clang lld git
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
# The dependencies build in a layer of their own.
RUN mkdir src && echo 'fn main() {}' > src/main.rs && touch src/lib.rs && cargo fetch --locked
ARG TARGETPLATFORM
ARG PROFILE=release
RUN xx-apk add --no-cache musl-dev gcc
RUN xx-cargo build --profile "$PROFILE" --locked --target-dir /target
COPY fonts/SHA256SUMS ./fonts/
COPY src ./src
RUN touch src/lib.rs src/main.rs \
  && xx-cargo build --profile "$PROFILE" --locked --target-dir /target \
  && cp "/target/$(xx-cargo --print-target-triple)/$PROFILE/pdf-maker" /pdf-maker \
  && xx-verify --static /pdf-maker

# The font packages of the Chromium image. The sums hold them to the very same files.
FROM --platform=$BUILDPLATFORM ${ALPINE_IMAGE} AS make-fonts
RUN apk add --no-cache font-freefont font-noto-cjk font-noto-emoji font-opensans py3-fonttools
COPY fonts /in
RUN python3 /in/build.py /usr/share/fonts /in/manrope /fonts \
  && cd /fonts && sha256sum -c /in/SHA256SUMS \
  && cp -R /in/licences /fonts/licences \
  && test "$(find /fonts -name '*.[ot]t[cf]' | wc -l)" -eq "$(wc -l < /in/SHA256SUMS)"

FROM scratch AS fonts
COPY --from=make-fonts /fonts /

FROM scratch AS base
COPY --from=make-fonts /fonts /fonts
COPY --from=build /pdf-maker /pdf-maker
# Template files may be put here. Without any, only the Markdown templates are drawn.
ENV TEMPLATES_DIR=/templates
LABEL org.opencontainers.image.source="https://github.com/piyush-gambhir/pdf-everything" \
      org.opencontainers.image.licenses="MIT"

FROM base AS lambda
LABEL org.opencontainers.image.description="AWS Lambda image for HTML and Markdown to PDF without a browser"
ENTRYPOINT ["/pdf-maker"]
CMD ["lambda"]

FROM base AS server
LABEL org.opencontainers.image.description="HTML and Markdown to PDF service without a browser"
USER 1001:1001
ENV PORT=8010
EXPOSE 8010
HEALTHCHECK --interval=30s --timeout=5s --start-period=5s --retries=3 CMD ["/pdf-maker", "health"]
ENTRYPOINT ["/pdf-maker"]
CMD ["serve"]
