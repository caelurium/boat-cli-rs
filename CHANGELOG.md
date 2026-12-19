# Changelog

## [0.11.0](https://github.com/caelurium/boat-cli-rs/compare/v0.10.1...v0.11.0) (2026-12-19)


### Features

* **access:** host sandbox ports and open desktop and browser sessions ([#18](https://github.com/caelurium/boat-cli-rs/issues/18)) ([82bcd4d](https://github.com/caelurium/boat-cli-rs/commit/82bcd4dcdcd3e67813405494521d1a40f6d7aa95))
* **agents:** prompt coding agents and follow or control conversations ([#20](https://github.com/caelurium/boat-cli-rs/issues/20)) ([7a4d2bb](https://github.com/caelurium/boat-cli-rs/commit/7a4d2bb7c649c2f485db43a6b8eb8b1bbcea4af9))
* **ai:** manage credential profiles, provider accounts and proxy access ([#32](https://github.com/caelurium/boat-cli-rs/issues/32)) ([651fe54](https://github.com/caelurium/boat-cli-rs/commit/651fe54f97dd2c7ae60e97f623ac14f4ca191585))
* **api-key:** manage scoped keys and inspect usage ([#30](https://github.com/caelurium/boat-cli-rs/issues/30)) ([e82bc57](https://github.com/caelurium/boat-cli-rs/commit/e82bc5749527b360cca417fbd57752e6106542bc))
* **app:** manage OAuth clients and product connections ([#35](https://github.com/caelurium/boat-cli-rs/issues/35)) ([cf544a7](https://github.com/caelurium/boat-cli-rs/commit/cf544a72ba431e006275c73a0b82a081f25629c0))
* **auth:** sign in with Boat OAuth and refresh saved sessions ([#9](https://github.com/caelurium/boat-cli-rs/issues/9)) ([adbe830](https://github.com/caelurium/boat-cli-rs/commit/adbe830dba970bf3d5d7e3e5b48837021199544c))
* **billing:** inspect plans and manage wallet settings ([#33](https://github.com/caelurium/boat-cli-rs/issues/33)) ([3568210](https://github.com/caelurium/boat-cli-rs/commit/35682102011e488c0058b51ded3b8d57970fdd8e))
* bootstrap boatr with CI and automated releases ([#1](https://github.com/caelurium/boat-cli-rs/issues/1)) ([f2f8489](https://github.com/caelurium/boat-cli-rs/commit/f2f848982a62bc8dac5f86151f4e1910b43e1aa9))
* **ci:** inspect GitHub jobs and manage Boat runners ([#36](https://github.com/caelurium/boat-cli-rs/issues/36)) ([da5bf32](https://github.com/caelurium/boat-cli-rs/commit/da5bf320b85b5dc27ce7d0c2d3fabd798f107886))
* **compliance:** manage agreements, subprocessors and retention ([#40](https://github.com/caelurium/boat-cli-rs/issues/40)) ([b7307f1](https://github.com/caelurium/boat-cli-rs/commit/b7307f18763d6c9e4b841fbcf64f16a9ace6cde0))
* **context:** select a default sandbox and resolve current and self ([#21](https://github.com/caelurium/boat-cli-rs/issues/21)) ([b82b582](https://github.com/caelurium/boat-cli-rs/commit/b82b5820a270c085902b683449ba36f57fb42099))
* **env:** manage sandbox environments, secrets and repositories ([#12](https://github.com/caelurium/boat-cli-rs/issues/12)) ([7847f81](https://github.com/caelurium/boat-cli-rs/commit/7847f8190a4b0073cb632fb29643c667f93317c6))
* **exec:** stream output and manage detached jobs and command history ([#14](https://github.com/caelurium/boat-cli-rs/issues/14)) ([2e910bd](https://github.com/caelurium/boat-cli-rs/commit/2e910bd8d9e351635f2fe0756e10ab169403b631))
* **files:** manage sandbox files and stream signed transfers ([#4](https://github.com/caelurium/boat-cli-rs/issues/4)) ([546e6bb](https://github.com/caelurium/boat-cli-rs/commit/546e6bb8e5d7602833ffada270d8baf15a0093c3))
* **integrations:** manage webhooks and telemetry exports ([#34](https://github.com/caelurium/boat-cli-rs/issues/34)) ([9cff449](https://github.com/caelurium/boat-cli-rs/commit/9cff449fbf899d32f351f6153b2b99c6e769e4c4))
* **key:** inspect customer keys and support sealed operations via Boat ([#39](https://github.com/caelurium/boat-cli-rs/issues/39)) ([761bea2](https://github.com/caelurium/boat-cli-rs/commit/761bea2490072bba5caeb0bdf0d2ce1e349e602c))
* **keys:** replace the Boat CLI helper with native SDK key workflows ([#42](https://github.com/caelurium/boat-cli-rs/issues/42)) ([dbfd949](https://github.com/caelurium/boat-cli-rs/commit/dbfd9495a598d01534dac690fa7f84730979dadd))
* manage Boat sandboxes and disconnect unresponsive OpenSSH sessions ([#3](https://github.com/caelurium/boat-cli-rs/issues/3)) ([4ff0ec2](https://github.com/caelurium/boat-cli-rs/commit/4ff0ec2f9b76a9ada2a503e44dc7e1e2e47e53e7))
* **network:** configure sandbox policies and wait for enforcement ([#25](https://github.com/caelurium/boat-cli-rs/issues/25)) ([359f297](https://github.com/caelurium/boat-cli-rs/commit/359f297fa9568a19013b1506f4b21d75cd67e974))
* **org:** manage wallets, membership and sandbox visibility defaults ([#28](https://github.com/caelurium/boat-cli-rs/issues/28)) ([3ba47ab](https://github.com/caelurium/boat-cli-rs/commit/3ba47ab04cb981a47ca255e7fcb7408a43f39e83))
* **org:** transfer ownership, migrate billing and delete organizations ([#38](https://github.com/caelurium/boat-cli-rs/issues/38)) ([ed571cf](https://github.com/caelurium/boat-cli-rs/commit/ed571cf8d3b2b4209b133f17a55dd7367eb0b225))
* **prompt:** attach files and request ultrafast mode ([#29](https://github.com/caelurium/boat-cli-rs/issues/29)) ([79bd076](https://github.com/caelurium/boat-cli-rs/commit/79bd076f884513d95531dc4a6a67c56cf0a27fda))
* **push:** stream Git-aware directory copies over SSH ([#7](https://github.com/caelurium/boat-cli-rs/issues/7)) ([7cf8644](https://github.com/caelurium/boat-cli-rs/commit/7cf8644cfcf46928b9682f94368e580f3efe8431))
* **run:** execute one-off sandbox jobs with cleanup ([#23](https://github.com/caelurium/boat-cli-rs/issues/23)) ([0b8af42](https://github.com/caelurium/boat-cli-rs/commit/0b8af4218911d405c51bd5557819913cf5894ed6))
* **sandbox:** add lifecycle updates, list filters and usage reporting ([#17](https://github.com/caelurium/boat-cli-rs/issues/17)) ([52c4c84](https://github.com/caelurium/boat-cli-rs/commit/52c4c84f4ea25e2d322f289ad2d56c449a08cc49))
* **sandbox:** expand provisioning and recover unreachable machines ([#24](https://github.com/caelurium/boat-cli-rs/issues/24)) ([e4eccfa](https://github.com/caelurium/boat-cli-rs/commit/e4eccfaa51e9afede8ab2dacafdadab7d380e70a))
* **sandbox:** extend restore options and environment policies ([#37](https://github.com/caelurium/boat-cli-rs/issues/37)) ([3153c43](https://github.com/caelurium/boat-cli-rs/commit/3153c43a89451ba7bdb82ee11bc8daa52c026c8d))
* **sharing:** manage sandbox visibility and snapshot share codes ([#26](https://github.com/caelurium/boat-cli-rs/issues/26)) ([331a088](https://github.com/caelurium/boat-cli-rs/commit/331a088aee73e5911fd19d3df8f1c5d114b22edc))
* **snapshots:** save, inspect, restore and delete sandbox snapshots ([#8](https://github.com/caelurium/boat-cli-rs/issues/8)) ([09c5acf](https://github.com/caelurium/boat-cli-rs/commit/09c5acf1ab1585c33fb5ad2cc75a5666acf643dd))


### Bug Fixes

* **cli:** restore access commands and complete profile and status filters ([#41](https://github.com/caelurium/boat-cli-rs/issues/41)) ([4868ffa](https://github.com/caelurium/boat-cli-rs/commit/4868ffaeaf5ba061d417912cbf1b30d3225f5928))
* **release:** verify published Boat archives without rebuilding them ([78e24f0](https://github.com/caelurium/boat-cli-rs/commit/78e24f055ae4ca12640d4f19f534454c5954dfe6))

## [0.10.1](https://github.com/caelurium/boat-cli-rs/compare/v0.10.0...v0.10.1) (2026-12-19)


### Bug Fixes

* **release:** verify published Boat archives without rebuilding them ([78e24f0](https://github.com/caelurium/boat-cli-rs/commit/78e24f055ae4ca12640d4f19f534454c5954dfe6))

## [0.10.0](https://github.com/caelurium/boat-cli-rs/compare/v0.9.0...v0.10.0) (2026-12-16)


### Features

* **keys:** replace the Boat CLI helper with native SDK key workflows ([#42](https://github.com/caelurium/boat-cli-rs/issues/42)) ([dbfd949](https://github.com/caelurium/boat-cli-rs/commit/dbfd9495a598d01534dac690fa7f84730979dadd))

## [0.9.0](https://github.com/caelurium/boat-cli-rs/compare/v0.8.0...v0.9.0) (2026-12-16)


### Features

* **ai:** manage credential profiles, provider accounts and proxy access ([#32](https://github.com/caelurium/boat-cli-rs/issues/32)) ([651fe54](https://github.com/caelurium/boat-cli-rs/commit/651fe54f97dd2c7ae60e97f623ac14f4ca191585))
* **api-key:** manage scoped keys and inspect usage ([#30](https://github.com/caelurium/boat-cli-rs/issues/30)) ([e82bc57](https://github.com/caelurium/boat-cli-rs/commit/e82bc5749527b360cca417fbd57752e6106542bc))
* **app:** manage OAuth clients and product connections ([#35](https://github.com/caelurium/boat-cli-rs/issues/35)) ([cf544a7](https://github.com/caelurium/boat-cli-rs/commit/cf544a72ba431e006275c73a0b82a081f25629c0))
* **billing:** inspect plans and manage wallet settings ([#33](https://github.com/caelurium/boat-cli-rs/issues/33)) ([3568210](https://github.com/caelurium/boat-cli-rs/commit/35682102011e488c0058b51ded3b8d57970fdd8e))
* **ci:** inspect GitHub jobs and manage Boat runners ([#36](https://github.com/caelurium/boat-cli-rs/issues/36)) ([da5bf32](https://github.com/caelurium/boat-cli-rs/commit/da5bf320b85b5dc27ce7d0c2d3fabd798f107886))
* **compliance:** manage agreements, subprocessors and retention ([#40](https://github.com/caelurium/boat-cli-rs/issues/40)) ([b7307f1](https://github.com/caelurium/boat-cli-rs/commit/b7307f18763d6c9e4b841fbcf64f16a9ace6cde0))
* **integrations:** manage webhooks and telemetry exports ([#34](https://github.com/caelurium/boat-cli-rs/issues/34)) ([9cff449](https://github.com/caelurium/boat-cli-rs/commit/9cff449fbf899d32f351f6153b2b99c6e769e4c4))
* **key:** inspect customer keys and support sealed operations via Boat ([#39](https://github.com/caelurium/boat-cli-rs/issues/39)) ([761bea2](https://github.com/caelurium/boat-cli-rs/commit/761bea2490072bba5caeb0bdf0d2ce1e349e602c))
* **org:** transfer ownership, migrate billing and delete organizations ([#38](https://github.com/caelurium/boat-cli-rs/issues/38)) ([ed571cf](https://github.com/caelurium/boat-cli-rs/commit/ed571cf8d3b2b4209b133f17a55dd7367eb0b225))
* **sandbox:** extend restore options and environment policies ([#37](https://github.com/caelurium/boat-cli-rs/issues/37)) ([3153c43](https://github.com/caelurium/boat-cli-rs/commit/3153c43a89451ba7bdb82ee11bc8daa52c026c8d))


### Bug Fixes

* **cli:** restore access commands and complete profile and status filters ([#41](https://github.com/caelurium/boat-cli-rs/issues/41)) ([4868ffa](https://github.com/caelurium/boat-cli-rs/commit/4868ffaeaf5ba061d417912cbf1b30d3225f5928))

## [0.8.0](https://github.com/caelurium/boat-cli-rs/compare/v0.7.0...v0.8.0) (2026-12-16)


### Features

* **agents:** prompt coding agents and follow or control conversations ([#20](https://github.com/caelurium/boat-cli-rs/issues/20)) ([7a4d2bb](https://github.com/caelurium/boat-cli-rs/commit/7a4d2bb7c649c2f485db43a6b8eb8b1bbcea4af9))
* **network:** configure sandbox policies and wait for enforcement ([#25](https://github.com/caelurium/boat-cli-rs/issues/25)) ([359f297](https://github.com/caelurium/boat-cli-rs/commit/359f297fa9568a19013b1506f4b21d75cd67e974))
* **org:** manage wallets, membership and sandbox visibility defaults ([#28](https://github.com/caelurium/boat-cli-rs/issues/28)) ([3ba47ab](https://github.com/caelurium/boat-cli-rs/commit/3ba47ab04cb981a47ca255e7fcb7408a43f39e83))
* **prompt:** attach files and request ultrafast mode ([#29](https://github.com/caelurium/boat-cli-rs/issues/29)) ([79bd076](https://github.com/caelurium/boat-cli-rs/commit/79bd076f884513d95531dc4a6a67c56cf0a27fda))
* **sharing:** manage sandbox visibility and snapshot share codes ([#26](https://github.com/caelurium/boat-cli-rs/issues/26)) ([331a088](https://github.com/caelurium/boat-cli-rs/commit/331a088aee73e5911fd19d3df8f1c5d114b22edc))

## [0.7.0](https://github.com/caelurium/boat-cli-rs/compare/v0.6.0...v0.7.0) (2026-12-16)


### Features

* **context:** select a default sandbox and resolve current and self ([#21](https://github.com/caelurium/boat-cli-rs/issues/21)) ([b82b582](https://github.com/caelurium/boat-cli-rs/commit/b82b5820a270c085902b683449ba36f57fb42099))
* **run:** execute one-off sandbox jobs with cleanup ([#23](https://github.com/caelurium/boat-cli-rs/issues/23)) ([0b8af42](https://github.com/caelurium/boat-cli-rs/commit/0b8af4218911d405c51bd5557819913cf5894ed6))
* **sandbox:** expand provisioning and recover unreachable machines ([#24](https://github.com/caelurium/boat-cli-rs/issues/24)) ([e4eccfa](https://github.com/caelurium/boat-cli-rs/commit/e4eccfaa51e9afede8ab2dacafdadab7d380e70a))

## [0.6.0](https://github.com/caelurium/boat-cli-rs/compare/v0.5.0...v0.6.0) (2026-12-16)


### Features

* **access:** host sandbox ports and open desktop and browser sessions ([#18](https://github.com/caelurium/boat-cli-rs/issues/18)) ([82bcd4d](https://github.com/caelurium/boat-cli-rs/commit/82bcd4dcdcd3e67813405494521d1a40f6d7aa95))

## [0.5.0](https://github.com/caelurium/boat-cli-rs/compare/v0.4.0...v0.5.0) (2026-12-16)


### Features

* **exec:** stream output and manage detached jobs and command history ([#14](https://github.com/caelurium/boat-cli-rs/issues/14)) ([2e910bd](https://github.com/caelurium/boat-cli-rs/commit/2e910bd8d9e351635f2fe0756e10ab169403b631))

## [0.4.0](https://github.com/caelurium/boat-cli-rs/compare/v0.3.0...v0.4.0) (2026-12-16)


### Features

* **env:** manage sandbox environments, secrets and repositories ([#12](https://github.com/caelurium/boat-cli-rs/issues/12)) ([7847f81](https://github.com/caelurium/boat-cli-rs/commit/7847f8190a4b0073cb632fb29643c667f93317c6))

## [0.3.0](https://github.com/caelurium/boat-cli-rs/compare/v0.2.0...v0.3.0) (2026-12-16)


### Features

* **auth:** sign in with Boat OAuth and refresh saved sessions ([#9](https://github.com/caelurium/boat-cli-rs/issues/9)) ([adbe830](https://github.com/caelurium/boat-cli-rs/commit/adbe830dba970bf3d5d7e3e5b48837021199544c))
* **snapshots:** save, inspect, restore and delete sandbox snapshots ([#8](https://github.com/caelurium/boat-cli-rs/issues/8)) ([09c5acf](https://github.com/caelurium/boat-cli-rs/commit/09c5acf1ab1585c33fb5ad2cc75a5666acf643dd))

## [0.2.0](https://github.com/caelurium/boat-cli-rs/compare/v0.1.0...v0.2.0) (2026-12-16)


### Features

* **files:** manage sandbox files and stream signed transfers ([#4](https://github.com/caelurium/boat-cli-rs/issues/4)) ([546e6bb](https://github.com/caelurium/boat-cli-rs/commit/546e6bb8e5d7602833ffada270d8baf15a0093c3))
* manage Boat sandboxes and disconnect unresponsive OpenSSH sessions ([#3](https://github.com/caelurium/boat-cli-rs/issues/3)) ([4ff0ec2](https://github.com/caelurium/boat-cli-rs/commit/4ff0ec2f9b76a9ada2a503e44dc7e1e2e47e53e7))
* **push:** stream Git-aware directory copies over SSH ([#7](https://github.com/caelurium/boat-cli-rs/issues/7)) ([7cf8644](https://github.com/caelurium/boat-cli-rs/commit/7cf8644cfcf46928b9682f94368e580f3efe8431))

## 0.1.0 (2026-12-15)


### Features

* bootstrap boatr with CI and automated releases ([#1](https://github.com/caelurium/boat-cli-rs/issues/1)) ([f2f8489](https://github.com/caelurium/boat-cli-rs/commit/f2f848982a62bc8dac5f86151f4e1910b43e1aa9))
