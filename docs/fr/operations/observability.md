# Observabilité

[Guide d’exploitation](README.md) › Observabilité

## Santé

Chaque service répond sur deux points, jamais exposés par Traefik :

| Point | Répond 200 quand | Utilisé par |
| --- | --- | --- |
| `/health/live` | le processus tourne | la vérification de santé de l’image |
| `/health/ready` | ses dépendances répondent (api et worker : PostgreSQL, Valkey, S3 ; mcp : l’API) ; 503 sinon, avec l’état de chacune | les vérifications de santé de compose, le choix des instances par Traefik |

`docker compose -f deploy/compose.yaml ps` montre donc `api` en mauvaise santé tant que PostgreSQL est arrêté, et Traefik n’envoie aucune requête à une instance qui ne peut pas la servir. Les services `backup` et `files-backup` passent en mauvaise santé quand une sauvegarde échoue ou prend du retard.

## Journaux

Les services écrivent un objet JSON par ligne sur la sortie standard (`LOG_FORMAT`), filtrés par `RUST_LOG`. Chaque requête donne une ligne INFO avec son statut et sa durée, et chaque ligne d’une requête porte `request_id` (l’en-tête `x-request-id`, renvoyé aussi dans la réponse, pour retrouver la requête d’un utilisateur), `method`, `route`, `tenant` et `client_ip`. Les changements d’administration (membres, rôles, effacements) utilisent la cible `audit`.

```sh
docker compose -f deploy/compose.yaml logs -f api worker
```

Sans le profil `observability`, Docker garde les journaux de chaque conteneur sur l’hôte, avec rotation par taille (`LOG_MAX_SIZE`, `LOG_MAX_FILES`). Ces journaux contiennent les adresses IP des clients : voir [Protection des données](data-protection.md).

## Le profil observability

Renseignez `OTEL_EXPORTER_OTLP_ENDPOINT=http://alloy:4318` (et `ALERT_EMAIL_TO` pour les alertes) dans `deploy/.env`, puis démarrez la stack avec `--profile observability`. Alloy collecte les journaux de chaque conteneur, reçoit les traces et métriques des services, et lit l’état des sauvegardes.

- Les **journaux** vont dans Loki, gardés `LOG_RETENTION` (6 mois par défaut), puis supprimés. Le journal d’accès de Traefik aussi ; il ne garde pas les paramètres des adresses.
- Les **traces** vont dans Tempo, gardées `TRACE_RETENTION` (14 jours) : une trace par requête, nommée d’après sa route (`GET /api/v1/reference-items/{id}`). Un en-tête W3C `traceparent` de l’appelant prolonge sa trace.
- Les **métriques** vont dans Prometheus, gardées `PROMETHEUS_RETENTION` (15 jours) : durées des requêtes par route et statut (`http_server_request_duration_seconds`), pool de la base (`db_client_connection_count`), métriques de Traefik, et état des sauvegardes.
- **Grafana** (`https://<MLBPP_DOMAIN>/grafana`, utilisateur `admin`, mot de passe dans `deploy/secrets/grafana_admin_password`) a les sources de données et le tableau de bord Dashboards › My Little Big Project Planner › Services, avec les objectifs de temps de réponse de la spécification. Explore cherche dans les journaux et les traces.

Pour envoyer la télémétrie vers un autre outil, faites pointer Alloy vers lui (`deploy/observability/config.alloy`) : les services ne parlent qu’au collecteur, dans le réseau de la stack.

## Alertes

Prometheus évalue les règles de `deploy/observability/alerts/`, et Alertmanager envoie les alertes par le serveur SMTP de la stack (secret `smtp_url`) à `ALERT_EMAIL_TO`, depuis `ALERT_EMAIL_FROM`, puis à nouveau une fois résolues. Sans `ALERT_EMAIL_TO`, elles ne sont visibles que dans Prometheus et Alertmanager.

| Alerte | Niveau | Quand |
| --- | --- | --- |
| `BackupRepositoryUnavailable` | critique | le dépôt de sauvegarde ne répond pas (disque, partage ou bucket disparu, mauvaise clé) |
| `BackupFailed` | critique | la dernière sauvegarde planifiée de la base a échoué |
| `BackupTooOld` | critique | aucune sauvegarde de la base ne s’est terminée depuis 26 heures |
| `WalArchivingFailing` | critique | PostgreSQL n’arrive pas à archiver ses WAL : les données perdues lors d’une panne ne sont plus bornées |
| `FilesBackupBehind` | critique | un fichier écrit dans le stockage n’a pas atteint sa sauvegarde depuis 30 minutes |
| `FilesBackupStopped` | critique | la copie des fichiers ne tourne pas |
| `BackupMetricsMissing`, `FilesBackupMetricsMissing` | avertissement | les vérifications des sauvegardes ne remontent plus rien |
| `FilesBackupPruneLate` | avertissement | le passage quotidien qui met de côté les fichiers supprimés n’a pas tourné depuis 2 jours |

Que faire pour chacune : [Sauvegardes et restauration](backup-and-restore.md#quand-une-alerte-se-déclenche).
