# syntax=docker/dockerfile:1
#
# Production image of the front end: both Angular applications, built once,
# served by nginx as static files (non-root, port 8080).
#
#   /          internal application (projects/app)
#   /portal/   request portal (projects/portal)
#
#   docker build -f deploy/docker/web.Dockerfile -t mlbpp-web .

ARG NODE_IMAGE=node:24-trixie@sha256:d1ad65ef0c4244223de9fb5fb5752cf756231585484fd1de67e1d66e156ca4c5
ARG RUNTIME_IMAGE=nginx:1.30-alpine@sha256:83cc137be6094da4a311e2882a048eb15d463ff06250f4c05dd611d27468bdce

FROM ${NODE_IMAGE} AS build
WORKDIR /src/web
COPY web/package.json web/package-lock.json ./
RUN --mount=type=cache,target=/root/.npm \
    npm ci --no-audit --no-fund
COPY web/ ./
RUN npx ng build app \
    && npx ng build portal --base-href /portal/

FROM ${RUNTIME_IMAGE}
LABEL org.opencontainers.image.title="mlbpp-web" \
      org.opencontainers.image.description="My Little Big Project Planner web applications" \
      org.opencontainers.image.source="https://github.com/argoleon/MyLittleBigProjectPlanner" \
      org.opencontainers.image.licenses="AGPL-3.0-only"
# The fixes of Alpine published since the base image.
RUN apk upgrade --no-cache
COPY deploy/docker/nginx/nginx.conf /etc/nginx/nginx.conf
COPY deploy/docker/nginx/default.conf /etc/nginx/conf.d/default.conf
COPY deploy/docker/nginx/security-headers.conf /etc/nginx/snippets/security-headers.conf
COPY --from=build /src/web/dist/app/browser /usr/share/nginx/html
COPY --from=build /src/web/dist/portal/browser /usr/share/nginx/html/portal
# Not served: lets the image SBOM (syft) list the npm dependencies.
COPY web/package.json web/package-lock.json /usr/share/doc/mlbpp-web/
# The AGPL text goes with the applications distributed.
COPY LICENSE /usr/share/doc/mlbpp-web/LICENSE
USER nginx
# 8080: the applications; 8081: the liveness probe only.
EXPOSE 8080 8081
HEALTHCHECK --interval=10s --timeout=5s --start-period=5s --retries=3 \
    CMD wget -q --spider http://127.0.0.1:8081/health/live || exit 1
