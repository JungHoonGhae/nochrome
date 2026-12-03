# syntax=docker/dockerfile:1
# Fair minimal Playwright/Chromium Docker baseline (node:22-slim + playwright-core + chromium-headless-shell).
FROM node:22-slim

ENV PLAYWRIGHT_BROWSERS_PATH=/ms-playwright
WORKDIR /bench

RUN npm init -y >/dev/null \
    && npm install --no-save playwright-core@1.58.2 \
    && npx playwright-core install --with-deps chromium-headless-shell \
    && rm -rf /var/lib/apt/lists/* /root/.npm

ENTRYPOINT ["node"]
