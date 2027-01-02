# Référence de configuration

[Guide d’exploitation](README.md) › Référence de configuration

Il y a deux sortes de variables :

- Les **variables de la stack** sont lues par `deploy/compose.yaml` dans `deploy/.env`. Elles nomment le domaine et les images, et règlent les services de la stack.
- Les **variables des services** sont lues par les programmes `api`, `worker` et `mcp` (les services `migrate` et `storage-check` utilisent l’image `api`). `compose.yaml` les fixe pour ses conteneurs. La plupart se changent depuis `deploy/.env`, et elles sont listées ici aussi pour faire tourner les programmes ailleurs. Celles marquées † ne sont pas transmises par `compose.yaml` : pour en changer une, ajoutez-la à l’`environment` du service dans un fichier de surcharge (`docker compose -f deploy/compose.yaml -f deploy/compose.override.yaml …`).

`deploy/.env.example` contient chaque variable avec sa valeur par défaut, prête à copier. La CI échoue quand une variable lue par le code ou par `compose.yaml` manque dans cette page, dans sa version anglaise ou dans `.env.example` (`just docs-check`).

**Secrets.** Une variable de service peut aussi être lue dans un fichier : renseignez `NOM_FILE` avec son chemin plutôt que `NOM` (par exemple `DATABASE_URL_FILE=/run/secrets/database_url`). Renseigner les deux est une erreur. `compose.yaml` passe ainsi chaque secret, depuis les fichiers de `deploy/secrets/` (voir [Installation](installation.md#3-secrets)). Les secrets n’ont pas de valeur par défaut.

## Variables de la stack

| Variable | Par défaut | Usage |
| --- | --- | --- |
| `MLBPP_DOMAIN` | (obligatoire) | Nom de domaine public |
| `ACME_EMAIL` | (aucune) | Contact du compte Let’s Encrypt, pour les avis d’expiration |
| `MLBPP_REGISTRY` | `ghcr.io/argoleon` | Registre des images |
| `MLBPP_VERSION` | `latest` | Version des images. Fixez une version en production, par exemple `v0.17.0` |
| `HTTP_PORT`, `HTTPS_PORT` | `80`, `443` | Ports publiés par Traefik |
| `MLBPP_HOST_RULE` | `MLBPP_DOMAIN` et ses sous-domaines | Règle Traefik qui remplace la règle d’hôte de chaque route publique |
| `MLBPP_PUBLIC_PORT` | (vide) | Port ajouté aux URL publiques construites par Keycloak, Grafana et l’API quand ce n’est pas 443, par exemple `:8443` |
| `BACKUP_TIME` | `02:00` | Heure (UTC) de la sauvegarde quotidienne de la base, et du passage quotidien de la sauvegarde des fichiers |
| `BACKUP_FULL_DAY` | `7` | Jour de la sauvegarde complète, de 1 (lundi) à 7 (dimanche) ; les autres jours prennent une sauvegarde différentielle |
| `BACKUP_INCR_HOURS` | `6` | Heures entre deux sauvegardes incrémentales, un diviseur de 24 ; `0` pour aucune |
| `BACKUP_RETENTION_FULL` | `4` | Sauvegardes complètes gardées, avec les sauvegardes et WAL qui en dépendent |
| `BACKUP_CHECK_SECONDS` | `300` | Secondes entre deux vérifications du dépôt de sauvegarde, pour les alertes |
| `POSTGRES_ARCHIVE_TIMEOUT` | `300` | Secondes au plus entre deux segments WAL archivés : borne les données perdues lors d’une panne |
| `FILES_BACKUP_RETENTION_DAYS` | `35` | Jours pendant lesquels un fichier supprimé reste dans la sauvegarde des fichiers. Gardez-la au-delà de celle de la base |
| `FILES_BACKUP_CHECK_SECONDS` | `300` | Secondes entre deux vérifications de la sauvegarde des fichiers (un fichier témoin écrit dans le stockage) |
| `ALERT_EMAIL_TO` | (aucune) | Profil `observability` : destinataires des alertes, séparés par des virgules. Vide : pas d’email |
| `ALERT_EMAIL_FROM` | `alerts@MLBPP_DOMAIN` | Expéditeur des alertes |
| `PROMETHEUS_RETENTION` | `15d` | Profil `observability` : conservation des métriques |
| `LOG_RETENTION` | `4320h` (6 mois) | Profil `observability` : conservation des journaux dans Loki. Ils contiennent les adresses IP des clients : gardez-la limitée |
| `TRACE_RETENTION` | `336h` (14 jours) | Profil `observability` : conservation des traces dans Tempo |
| `LOG_MAX_SIZE`, `LOG_MAX_FILES` | `20m`, `5` | Journaux des conteneurs gardés sur l’hôte, avec rotation par taille : taille d’un fichier, fichiers par conteneur |

`compose.yaml` transmet aussi ces variables de service depuis `deploy/.env` : `PUBLIC_URL`, `MAIL_FROM`, `TENANCY_MODE`, `TENANT_DEFAULT_SLUG`, `TENANT_BASE_DOMAIN`, les variables `BOOTSTRAP_…`, `HELP_URL`, `S3_BUCKET`, `ATTACHMENT_MAX_BYTES`, les limites de débit, `DATABASE_MAX_CONNECTIONS`, `WORKER_POLL_INTERVAL_MS`, `AUTOMATION_RUNS_PER_HOUR`, `RUST_LOG`, `LOG_FORMAT`, `SHUTDOWN_GRACE_SECS` et `OTEL_EXPORTER_OTLP_ENDPOINT`.

## Variables des services

### Tous les services

| Variable | Services | Par défaut | Usage |
| --- | --- | --- | --- |
| `RUST_LOG` | tous | `info` | Filtre des journaux, dans la syntaxe de l’EnvFilter de `tracing`, par exemple `info,api=debug` |
| `LOG_FORMAT` | tous | `json` | `json` : un objet par ligne, avec le `request_id` de la requête ; `text` : pour le développement |
| `SHUTDOWN_GRACE_SECS` | tous | `30` | Secondes laissées aux requêtes ou tâches en cours après SIGTERM |
| `OTEL_EXPORTER_OTLP_ENDPOINT` | tous | (aucune) | Collecteur OpenTelemetry qui reçoit traces et métriques (OTLP sur HTTP), par exemple `http://alloy:4318`. Vide : rien n’est exporté |

### Base de données

| Variable | Services | Par défaut | Usage |
| --- | --- | --- | --- |
| `DATABASE_URL` | api, worker | (obligatoire, secret) | URL de connexion du rôle d’exécution `mlbpp_app` (non propriétaire, sans `BYPASSRLS`) |
| `DATABASE_MIGRATION_URL` | api, migrate, storage-check | (aucune, secret) | URL de connexion du rôle propriétaire `mlbpp_owner`. Renseignée sur `api`, elle applique les migrations en attente au démarrage ; `compose.yaml` les lance plutôt dans le service `migrate` |
| `DATABASE_MAX_CONNECTIONS` | api, worker | `10` | Connexions du pool par instance (`compose.yaml` la transmet à l’api seulement) |
| `DATABASE_ACQUIRE_TIMEOUT_SECS` † | api, worker | `5` | Secondes d’attente d’une connexion libre du pool avant d’échouer |
| `DATABASE_STATEMENT_TIMEOUT_SECS` † | api | `30` | Secondes pendant lesquelles PostgreSQL exécute une requête de l’api avant de l’annuler |

### Valkey, stockage et antivirus

| Variable | Services | Par défaut | Usage |
| --- | --- | --- | --- |
| `VALKEY_URL` | api (obligatoire), worker | (secret) | Valkey : sessions, limites de débit, exports de données personnelles. Vérifié par `/health/ready` |
| `S3_ENDPOINT` | api, worker, storage-check | (aucune) | Stockage S3 des pièces jointes, par exemple `http://seaweedfs:8333`. Vide : les pièces jointes répondent 503 |
| `S3_BUCKET` | api, worker, storage-check | `mlbpp-attachments` | Bucket. Les navigateurs l’atteignent à l’adresse même de l’application, sous `/<S3_BUCKET>/` |
| `S3_REGION` † | api, worker, storage-check | `us-east-1` | Région du stockage |
| `S3_ACCESS_KEY`, `S3_SECRET_KEY` | api, worker, storage-check | (secret) | Clés du stockage, obligatoires dès que `S3_ENDPOINT` est renseigné |
| `CLAMAV_ADDR` | worker | (aucune) | Démon ClamAV, `hôte:port`. Vide : les fichiers restent « Analyse en cours » |
| `ATTACHMENT_MAX_BYTES` | api | `52428800` (50 Mo) | Plus grande pièce jointe, 100 Mo au plus |

### Organisations

| Variable | Services | Par défaut | Usage |
| --- | --- | --- | --- |
| `TENANCY_MODE` | api, migrate | `single` | `single` : une organisation quel que soit le nom d’hôte ; `multi` : un sous-domaine par organisation |
| `TENANT_DEFAULT_SLUG` | api, migrate | `default` | Mode une organisation : l’organisation servie |
| `TENANT_BASE_DOMAIN` | api, migrate | (obligatoire en mode multi) | Mode multi : domaine de base ; `acme.example.org` sert l’organisation `acme` |
| `BOOTSTRAP_ADMIN_EMAIL` | migrate | (aucune) | Premier administrateur et super administrateur de la plateforme, créé au premier démarrage seulement. Vide : rien n’est créé |
| `BOOTSTRAP_ADMIN_NAME` | migrate | `Administrator` | Son nom |
| `BOOTSTRAP_ADMIN_PASSWORD` | migrate | (secret) | Son mot de passe, 12 caractères ou plus |
| `BOOTSTRAP_TENANT_SLUG` | migrate | `TENANT_DEFAULT_SLUG` | Identifiant de la première organisation : obligatoire en mode multi ; en mode une organisation, laissez-le vide (seul `TENANT_DEFAULT_SLUG` est accepté) |
| `BOOTSTRAP_TENANT_NAME` | migrate | `Default` | Son nom |

### API

| Variable | Par défaut | Usage |
| --- | --- | --- |
| `API_BIND_ADDR` † | (obligatoire ; `0.0.0.0:8080` dans l’image) | Adresse et port d’écoute de l’API |
| `PUBLIC_URL` | `https://MLBPP_DOMAIN` | Adresse publique de l’application, pour les liens des emails (le worker la lit aussi). Jamais tirée de la requête. Mode multi : `https://{tenant}.planner.example.org` |
| `HELP_URL` | le guide utilisateur sur GitHub, à la version installée | Adresse du guide utilisateur ouvert par le menu d’aide. `{lang}` est remplacé par la langue de l’utilisateur (`en`, `fr`) et `{version}` par la version installée, par exemple `https://intranet.example.org/guide-planner/{lang}/` |
| `API_REQUEST_TIMEOUT_SECS` † | `30` | Durée maximale d’une requête, en secondes ; 408 au-delà |
| `API_BODY_LIMIT_BYTES` † | `2097152` (2 Mio) | Plus grand corps de requête ; 413 au-delà. Les pièces jointes ne passent pas par l’API |
| `SESSION_COOKIE_SECURE` † | `true` | Cookies de session en HTTPS seulement. À désactiver uniquement pour le développement en HTTP simple |
| `SESSION_IDLE_MINUTES` † | `480` (8 h) | Une session se termine après autant de minutes sans requête |
| `SESSION_MAX_AGE_HOURS` † | `72` (3 jours) | Une session se termine au plus tard autant d’heures après la connexion |
| `DATA_ENCRYPTION_KEY` | (obligatoire, secret) | Clé AES-256, 32 octets aléatoires en base64, qui chiffre les secrets de la vérification en deux étapes et ceux des fournisseurs d’identité. Elle chiffre aussi les jetons des sources d’imports et les autorisations des sources externes des champs : le `worker` la lit également, et les deux attendent sans elle |
| `OIDC_ALLOW_HTTP` † | `false` | Accepter des fournisseurs d’identité en HTTP simple : développement et tests seulement |
| `OIDC_ALLOW_PRIVATE_ADDRESSES` † | `true` en mode `single`, `false` en `multi` | Accepter des fournisseurs d’identité aux adresses d’un réseau privé. En mode `multi`, ne l’activez que si vous faites confiance aux administrateurs de toutes les organisations |
| `IMPORT_ALLOW_HTTP` † | `false` | `api` et `worker` : accepter des sources d’imports et des sources externes de champs en HTTP simple : développement et tests seulement |
| `IMPORT_ALLOW_PRIVATE_ADDRESSES` | `false` | `api` et `worker` : accepter des sources d’imports et des sources externes de champs aux adresses d’un réseau privé, comme un OpenProject ou un ERP installé chez vous. Jira Cloud n’en a pas besoin. En mode `multi`, ne l’activez que si vous faites confiance aux administrateurs de toutes les organisations |
| `PORTAL_ANONYMOUS_HOURLY_LIMIT` | `5` | Demandes sans compte sur un portail, par heure, par adresse et par email (1 à 1 000) |
| `PORTAL_RATE_LIMIT_PER_MINUTE` | `300` | Requêtes par minute à l’API d’un portail, sauf si le portail fixe sa propre limite |
| `PORTAL_TENANT_RATE_LIMIT_PER_MINUTE` | `1000` | Requêtes par minute à tous les portails d’une organisation |
| `PORTAL_ADDRESS_RATE_LIMIT_PER_MINUTE` | `120` | Requêtes par minute aux portails depuis une même adresse. À augmenter si beaucoup de demandeurs partagent une adresse, comme les bureaux d’un client |
| `API_TOKEN_RATE_LIMIT_PER_MINUTE` | `600` | Requêtes par minute par jeton d’API ou application OAuth |
| `API_USER_RATE_LIMIT_PER_MINUTE` | `1200` | Requêtes par minute par personne, dans l’application web |
| `API_ADDRESS_RATE_LIMIT_PER_MINUTE` | `300` | Requêtes par minute par adresse, sans identifiant valide |
| `API_TENANT_RATE_LIMIT_PER_MINUTE` | `6000` | Requêtes par minute de tous les jetons d’une organisation, sauf quota propre fixé par le super administrateur |

Au-delà d’une limite, l’API répond 429 avec `Retry-After` ; chaque réponse comptée porte les en-têtes `RateLimit-*`.

### Worker

| Variable | Par défaut | Usage |
| --- | --- | --- |
| `SMTP_URL` | (obligatoire, secret) | Serveur SMTP : `smtp://hôte:587?tls=required` (STARTTLS), `smtps://hôte:465` (TLS) ou `smtp://hôte:25` (en clair, relais local seulement), avec le compte dans l’URL au besoin |
| `MAIL_FROM` | `My Little Big Project Planner <noreply@MLBPP_DOMAIN>` | Expéditeur des emails |
| `WORKER_POLL_INTERVAL_MS` | `1000` | Pause entre deux lectures d’une file de tâches vide |
| `AUTOMATION_RUNS_PER_HOUR` | `2000` | Exécutions des automatisations d’une organisation en une heure ; au-delà, elles ne s’exécutent pas et leur journal le dit |
| `WORKER_HEALTH_ADDR` † | `0.0.0.0:8081` | Adresse des points de santé du worker, ses seuls points HTTP |

### Serveur MCP

| Variable | Par défaut | Usage |
| --- | --- | --- |
| `MCP_BIND_ADDR` † | (obligatoire ; `0.0.0.0:8090` dans l’image) | Adresse et port d’écoute du serveur MCP |
| `MCP_API_BASE_URL` | (obligatoire) | Adresse de l’API qu’il appelle, `http://api:8080` dans la stack |
