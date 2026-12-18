# Development image of the Angular front end (ng serve, ng test, client
# generation). Used by the `web` service of deploy/compose.dev.yaml.
# Playwright gets its own image with L01-US07.

FROM node:24-trixie

# fontTools (MIT) and Brotli (MIT) cut the icon font down to the icons the
# code uses (`just icons`, web/scripts/subset-icons.py).
RUN apt-get update \
    && apt-get install -y --no-install-recommends python3-fonttools python3-brotli \
    && rm -rf /var/lib/apt/lists/*

# Commands run with the host user's uid (see the justfile). The npm cache
# lives in a named volume; Docker copies these permissions on first use.
ENV HOME=/home/dev \
    npm_config_cache=/npm-cache \
    NG_CLI_ANALYTICS=false
RUN mkdir -p /home/dev /npm-cache \
    && chmod 1777 /home/dev /npm-cache

WORKDIR /workspace/web
