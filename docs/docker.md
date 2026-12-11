# GoldRust в Docker

Образ рассчитан на Linux x86-64. Профиль по умолчанию использует протокол 248 и резервирует два места из 100 для игроков, остальные занимает 98 неподвижных ботов. Для запуска без ботов задайте `server.fake_clients = 0` в TOML. Для обычного клиента CS 1.6 используйте конфигурацию с `server.max_players` до 32. [Спецификация протокола 248](extended-player-limit.md)

## Публикация через GitHub

После отправки в `main` workflow `Container image` соберёт образ, запустит `--help` внутри контейнера и опубликует `ghcr.io/rust-cs/hlds-beta` с тегами `latest` и `sha-<полный SHA коммита>`. На отдельном сервере можно указать тег `sha-…` через `GOLDRUST_IMAGE`, чтобы использовать конкретную сборку.

Публичный пакет GHCR доступен для скачивания без входа. Для закрытого пакета войдите в `ghcr.io` на сервере токеном с доступом `read:packages`. Видимость пакета задаётся отдельно от видимости репозитория. [Документация GitHub Container Registry](https://docs.github.com/en/packages/working-with-a-github-packages-registry/working-with-the-container-registry)

## Запуск на сервере

Скопируйте в рабочую папку `compose.yaml` и выбранный TOML из репозитория. Укажите абсолютный путь к каталогу с установленной игрой. Внутри него должны быть `cstrike/delta.lst`, `cstrike/maps/de_dust2.bsp` и игровые ресурсы, доступные на чтение контейнеру.

```sh
export CSTRIKE_BASE_DIR=/srv/cs16
docker compose pull
docker compose up -d
docker compose logs -f goldrust
```

Compose публикует `27015/udp`. Если нужен другой внешний порт, задайте `GOLDRUST_PORT`. Для подключения с другого компьютера в клиенте используйте адрес хоста и опубликованный UDP-порт. Для обычных клиентов можно задать `GOLDRUST_CONFIG=./server.windows.example.toml`.

Для своей карты положите её `.bsp` в `cstrike/maps` и укажите имя без расширения в `maps.start` и `maps.cycle`. На карте с 50 точками T и 50 точками CT боты занимают по 49 точек, оставляя по одной каждой команде. Для этой проверки игроки выбирают разные команды.

## Локальная сборка

```sh
docker build -t hlds-beta:local .
export GOLDRUST_IMAGE=hlds-beta:local
export CSTRIKE_BASE_DIR=/srv/cs16
docker compose up -d --pull never
```

Готовый архив образа `hlds-beta-linux-amd64.docker.tar` можно перенести на хост и импортировать без реестра. Выполните `docker image load -i hlds-beta-linux-amd64.docker.tar`, затем запустите Compose с `GOLDRUST_IMAGE=hlds-beta:local` и `--pull never`.
