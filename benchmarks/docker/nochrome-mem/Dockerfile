# syntax=docker/dockerfile:1
# Thin shell wrapper over nochrome:kr strictly for measuring Linux cgroup v2 memory.peak.
ARG BASE_IMAGE=nochrome:kr

FROM ${BASE_IMAGE} AS nc
FROM alpine:latest

COPY --from=nc /nochrome /nochrome
COPY --from=nc /usr/share/fonts/nochrome /usr/share/fonts/nochrome
COPY --from=nc /licenses /licenses
ENTRYPOINT ["/bin/sh", "-c"]
