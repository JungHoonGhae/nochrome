# syntax=docker/dockerfile:1
# Reproducible WeasyPrint baseline container for cross-engine comparison.
FROM python:3.12-slim

RUN apt-get update && apt-get install -y --no-install-recommends \
        libpango-1.0-0 libpangocairo-1.0-0 libpangoft2-1.0-0 \
        libgdk-pixbuf-2.0-0 libffi8 shared-mime-info fonts-noto-cjk \
    && pip install --no-cache-dir weasyprint==63.1 \
    && rm -rf /var/lib/apt/lists/*

ENTRYPOINT ["weasyprint"]
