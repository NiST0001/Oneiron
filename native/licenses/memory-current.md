# Hindsight dev4 · Windows x64, macOS arm64/x64 and Linux x64

## Current CPython 3.11 dependency pins

Input: [requirements.txt](../hindsight/requirements.txt). Linux wheel metadata below; Windows also uses colorama 0.4.6 (BSD-3-Clause). See the built runtime’s `licenses/wheels.json` for target-specific provenance.

| Wheel | Version | Declared |
|---|---|---|
| aiohappyeyeballs | 2.7.1 | PSF-2.0 |
| aiohttp | 3.14.5 | Apache-2.0 AND MIT |
| aiosignal | 1.4.0 | Apache 2.0 |
| alembic | 1.20.1 | MIT |
| annotated-doc | 0.0.7 | MIT |
| annotated-types | 0.9.0 | MIT |
| anyio | 4.16.0 | MIT |
| asgiref | 3.14.0 | BSD-3-Clause |
| asyncpg | 0.32.0 | Apache-2.0 |
| attrs | 26.1.0 | MIT |
| certifi | 2026.11.20 | MPL-2.0 |
| charset-normalizer | 3.5.3 | MIT |
| croniter | 8.0.1 | MIT |
| dateparser | 1.5.1 | BSD-3-Clause |
| distro | 1.9.0 | Apache License, Version 2.0 |
| fastapi | 0.169.1 | MIT |
| frozenlist | 1.8.0 | Apache-2.0 |
| googleapis-common-protos | 1.76.0 | Apache-2.0 |
| greenlet | 3.5.6 | MIT AND PSF-2.0 |
| h11 | 0.16.0 | MIT |
| httpcore | 1.0.9 | BSD-3-Clause |
| httpcore2 | 2.18.2 | BSD-3-Clause |
| httpx | 0.29.0 | BSD-3-Clause |
| httpx2 | 2.18.2 | BSD-3-Clause |
| idna | 3.22 | BSD-3-Clause |
| jiter | 0.21.0 | MIT |
| json_repair | 0.64.11 | MIT |
| Mako | 1.4.3 | MIT |
| markdown-it-py | 4.4.0 | MIT License |
| MarkupSafe | 3.0.4 | BSD-3-Clause |
| mdurl | 0.1.2 | MIT License |
| multidict | 7.3.0 | Apache-2.0 |
| numpy | 2.4.6 | BSD-3-Clause AND 0BSD AND MIT AND Zlib AND CC0-1.0 |
| obstore | 0.12.1 | MIT License |
| openai | 3.76.1 | Apache-2.0 |
| opentelemetry-api | 1.46.2 | Apache-2.0 |
| opentelemetry-exporter-http-transport | 0.67b2 | Apache-2.0 |
| opentelemetry-exporter-otlp-common | 0.67b2 | Apache-2.0 |
| opentelemetry-exporter-otlp-proto-common | 1.46.2 | Apache-2.0 |
| opentelemetry-exporter-otlp-proto-http | 1.46.2 | Apache-2.0 |
| opentelemetry-exporter-prometheus | 0.67b2 | Apache-2.0 |
| opentelemetry-instrumentation | 0.67b2 | Apache-2.0 |
| opentelemetry-instrumentation-asgi | 0.67b2 | Apache-2.0 |
| opentelemetry-instrumentation-fastapi | 0.67b2 | Apache-2.0 |
| opentelemetry-proto | 1.46.2 | Apache-2.0 |
| opentelemetry-sdk | 1.46.2 | Apache-2.0 |
| opentelemetry-semantic-conventions | 0.67b2 | Apache-2.0 |
| opentelemetry-util-http | 0.67b2 | Apache-2.0 |
| orjson | 3.13.0 | MPL-2.0 AND (Apache-2.0 OR MIT) |
| packaging | 26.4 | Apache-2.0 OR BSD-2-Clause |
| pgvector | 0.5.1 | MIT |
| prometheus_client | 0.27.0 | Apache-2.0 AND BSD-2-Clause |
| propcache | 0.5.4 | Apache-2.0 |
| protobuf | 7.37.1 | BSD-3-Clause |
| pydantic | 2.14.4 | MIT |
| pydantic_core | 2.50.5 | MIT |
| Pygments | 2.21.1 | BSD-2-Clause |
| python-dateutil | 4.0.0 | BSD-3-Clause |
| python-dotenv | 1.2.5 | BSD-3-Clause |
| pytz | 2026.6 | MIT |
| regex | 2026.12.31 | Apache-2.0 AND CNRI-Python |
| requests | 2.34.2 | Apache-2.0 |
| rich | 15.0.0 | MIT |
| six | 1.17.0 | MIT |
| sniffio | 1.3.1 | MIT OR Apache-2.0 |
| SQLAlchemy | 2.1.10 | MIT |
| starlette | 1.11.2 | BSD-3-Clause |
| toktok-rs | 0.5.0 | MIT |
| tqdm | 4.70.2 | MPL-2.0 AND MIT |
| truststore | 0.10.5 | MIT |
| typing-inspection | 0.4.5 | MIT |
| typing_extensions | 4.16.0 | PSF-2.0 |
| tzdata | 2026.6 | Apache-2.0 |
| tzlocal | 5.4.5 | MIT |
| urllib3 | 2.8.1 | MIT |
| wrapt | 2.5.2 | BSD-2-Clause |
| yarl | 1.25.1 | Apache-2.0 |

## Historical runtime evidence

The four [CI runtime archives](https://github.com/NiST0001/Oneiron/actions/runs/50500135983) have the same 71 package names and versions as the Linux inventory below. See each runtime’s `licenses/wheels.json` for its specific wheel URLs and hashes. The original counts below exclude these supplemental texts:

- obstore 0.8.2: [MIT · Copyright (c) 2024 Development Seed](memory/obstore-MIT.txt) · [upstream py-v0.8.2](https://github.com/developmentseed/obstore/blob/fbaeb7fa772f21e9b8f54b7eeb1f19a3f5b07336/LICENSE).
- opentelemetry-util-http 0.65b0: [Apache-2.0](memory/opentelemetry-Apache.txt) · [upstream v0.65b0](https://github.com/open-telemetry/opentelemetry-python-contrib/tree/a5470c666947acddc24fd4064ec7c1b169dfe8b6). The repository’s additional [BSD-3-Clause notice](memory/opentelemetry-BSD3.txt) is retained separately.
- [MPL source downloads and SHA-256](SOURCE-OFFER.md#python-packages).

## Original Linux x64 inventory

Input: `dependency-notices.json` · SHA-256 `27ac57f91c2ada7a74e9b1b9eda2bdca37956ca4ccacc759e1d1829e6a7109ab`. Source inventory, not a linked binary SBOM or a grant of rights.

Values are package declarations (first line or classifiers), not conclusions. The last column counts entries in `noticePaths` in the original Linux inventory. All 71 `licenseConcluded` entries in the source remain `NOASSERTION`.

| Wheel | Version | Metadata field | Value | Bundled notice paths |
|---|---|---|---|---|
| aiohappyeyeballs | 2.6.1 | License | PSF-2.0 | 1 |
| aiohttp | 3.14.3 | License | Apache-2.0 AND MIT | 2 |
| aiosignal | 1.4.0 | License | Apache 2.0 | 1 |
| alembic | 1.17.1 | License-Expression | MIT | 1 |
| annotated-doc | 0.0.4 | License-Expression | MIT | 1 |
| annotated-types | 0.7.0 | Classifier | License :: OSI Approved :: MIT License | 1 |
| anyio | 4.14.2 | License-Expression | MIT | 1 |
| asgiref | 3.11.0 | License | BSD-3-Clause | 1 |
| asyncpg | 0.30.0 | License | Apache License, Version 2.0 | 1 |
| attrs | 25.4.0 | License-Expression | MIT | 1 |
| certifi | 2025.10.5 | License | MPL-2.0 | 1 |
| charset-normalizer | 3.4.4 | License | MIT | 1 |
| croniter | 6.2.2 | License-Expression | MIT | 1 |
| dateparser | 1.4.2 | License-Expression | BSD-3-Clause | 1 |
| distro | 1.9.0 | License | Apache License, Version 2.0 | 1 |
| fastapi | 0.136.3 | License-Expression | MIT | 1 |
| frozenlist | 1.8.0 | License | Apache-2.0 | 1 |
| googleapis-common-protos | 1.75.0 | License | Apache 2.0 | 1 |
| greenlet | 3.2.4 | License | MIT AND Python-2.0 | 2 |
| h11 | 0.16.0 | License | MIT | 1 |
| httpcore | 1.0.9 | License-Expression | BSD-3-Clause | 1 |
| httpx | 0.28.1 | License | BSD-3-Clause | 1 |
| idna | 3.15 | License-Expression | BSD-3-Clause | 1 |
| jiter | 0.12.0 | Classifier | License :: OSI Approved :: MIT License | 1 |
| json-repair | 0.63.2 | License-Expression | MIT | 1 |
| mako | 1.4.3 | License-Expression | MIT | 1 |
| markdown-it-py | 4.0.0 | Classifier | License :: OSI Approved :: MIT License | 2 |
| markupsafe | 3.0.3 | License-Expression | BSD-3-Clause | 1 |
| mdurl | 0.1.2 | Classifier | License :: OSI Approved :: MIT License | 1 |
| multidict | 6.9.1 | License | Apache License 2.0 | 1 |
| numpy | 2.3.4 | License | Copyright (c) 2005-2025, NumPy Developers. (multiline BSD terms and bundled components; see wheel notices) | 4 |
| obstore | 0.8.2 | Classifier | License :: OSI Approved :: MIT License | 0 |
| openai | 2.24.0 | License | Apache-2.0 | 1 |
| opentelemetry-api | 1.44.0 | License-Expression | Apache-2.0 | 1 |
| opentelemetry-exporter-otlp-proto-common | 1.44.0 | License-Expression | Apache-2.0 | 1 |
| opentelemetry-exporter-otlp-proto-http | 1.44.0 | License-Expression | Apache-2.0 | 1 |
| opentelemetry-exporter-prometheus | 0.65b0 | License-Expression | Apache-2.0 | 1 |
| opentelemetry-instrumentation | 0.65b0 | License-Expression | Apache-2.0 | 1 |
| opentelemetry-instrumentation-asgi | 0.65b0 | License-Expression | Apache-2.0 | 1 |
| opentelemetry-instrumentation-fastapi | 0.65b0 | License-Expression | Apache-2.0 | 1 |
| opentelemetry-proto | 1.44.0 | License-Expression | Apache-2.0 | 1 |
| opentelemetry-sdk | 1.44.0 | License-Expression | Apache-2.0 | 1 |
| opentelemetry-semantic-conventions | 0.65b0 | License-Expression | Apache-2.0 | 1 |
| opentelemetry-util-http | 0.65b0 | License-Expression | Apache-2.0 | 0 |
| orjson | 3.12.0 | License-Expression | MPL-2.0 AND (Apache-2.0 OR MIT) | 3 |
| packaging | 25.0 | Classifier | License :: OSI Approved :: Apache Software License, License :: OSI Approved :: BSD License | 3 |
| pgvector | 0.4.1 | License | MIT | 1 |
| prometheus-client | 0.23.1 | License-Expression | Apache-2.0 AND BSD-2-Clause | 2 |
| propcache | 0.4.1 | License | Apache-2.0 | 2 |
| protobuf | 7.35.1 | License | 3-Clause BSD License | 1 |
| pydantic | 2.12.5 | License-Expression | MIT | 1 |
| pydantic-core | 2.41.5 | License-Expression | MIT | 1 |
| pygments | 2.20.0 | License-Expression | BSD-2-Clause | 1 |
| python-dateutil | 2.9.0.post0 | License | Dual License (classifiers: BSD, Apache) | 1 |
| python-dotenv | 1.2.2 | License | BSD-3-Clause | 1 |
| pytz | 2025.2 | License | MIT | 1 |
| regex | 2026.9.3 | License-Expression | Apache-2.0 AND CNRI-Python | 1 |
| requests | 2.34.2 | License | Apache-2.0 | 2 |
| rich | 14.2.0 | License | MIT | 1 |
| six | 1.17.0 | License | MIT | 1 |
| sniffio | 1.3.1 | License | MIT OR Apache-2.0 | 3 |
| sqlalchemy | 2.0.44 | License | MIT | 1 |
| starlette | 1.3.1 | License-Expression | BSD-3-Clause | 1 |
| toktok-rs | 0.1.3 | License-Expression | MIT | 3 |
| tqdm | 4.67.1 | License | MPL-2.0 AND MIT | 1 |
| typing-extensions | 4.15.0 | License-Expression | PSF-2.0 | 1 |
| typing-inspection | 0.4.2 | License-Expression | MIT | 1 |
| tzlocal | 5.3.1 | License | MIT | 1 |
| urllib3 | 2.8.0 | License-Expression | MIT | 1 |
| wrapt | 1.17.3 | License | BSD | 1 |
| yarl | 1.22.0 | License | Apache-2.0 | 2 |
