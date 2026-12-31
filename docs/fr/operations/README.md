# Guide d’exploitation

Comment installer, configurer, mettre à jour et faire tourner My Little Big Project Planner avec Docker Compose. In English: [Operations guide](../../en/operations/README.md).

| Page | Contenu |
| --- | --- |
| [Installation](installation.md) | Prérequis, première installation, première organisation et super administrateur, TLS, profils optionnels |
| [Référence de configuration](configuration.md) | Toutes les variables de la stack et des services, et les secrets |
| [Mises à jour](upgrades.md) | Passer à une nouvelle version, migrations de la base, retour en arrière |
| [Environnements](environments.md) | Recette et production : versions candidates, déploiement, vérification et retour en arrière depuis un poste de travail |
| [Mise en production](go-live.md) | De la branche de version à la production : tours de recette, liste de contrôle du go/no-go, retour en arrière |
| [Membres et connexion](members-and-sign-in.md) | Sessions, vérification en deux étapes, fournisseurs d’identité (OIDC, SAML, LDAP), membres et invitations |
| [Montée en charge et pièces jointes](scaling.md) | Plus d’instances, stockage des pièces jointes, antivirus et limites |
| [Observabilité](observability.md) | Points de santé, journaux, traces, métriques, tableau de bord, alertes |
| [Sauvegardes et restauration](backup-and-restore.md) | Sauvegarde de la base et des fichiers, restauration à un instant donné, exercice de restauration |
| [Protection des données (RGPD)](data-protection.md) | Conservation des journaux, export et effacement des données personnelles, ce qui reste dans les sauvegardes |
| [Exporter une organisation](organization-export.md) | L’archive de toutes ses données et de tous ses fichiers : qui la demande, conservation, format, avant une suppression |

Le guide utilisateur, pour les personnes qui utilisent l’application, est dans [Guide utilisateur](../user-guide/README.md).

## L’architecture en une page

Toute la stack tourne sur une seule machine (spécification §17). Traefik reçoit chaque requête et l’envoie au bon service. Les services applicatifs ne gardent aucun état : `api` et `worker` peuvent tourner en plusieurs instances.

| Service | Image | Rôle | Instances |
| --- | --- | --- | --- |
| `traefik` | `traefik:v3.7` | Proxy inverse, TLS (Let’s Encrypt), répartition de charge, journal d’accès | 1 |
| `web` | `mlbpp-web` | Les deux applications Angular, servies par nginx : `/` (application interne), `/portal/` (portail de demandes) | 1 ou plus |
| `api` | `mlbpp-api` | API REST, sous `/api` | `--scale api=N` |
| `worker` | `mlbpp-worker` | Tâches de fond : emails, analyse antivirus, exports, récurrences (aucune route publique) | `--scale worker=N` |
| `mcp` | `mlbpp-mcp` | Serveur MCP pour les assistants IA, sous `/mcp`. Il vérifie chaque requête auprès de l’API | 1 ou plus |
| `migrate` | `mlbpp-api` | Applique les migrations de la base, puis s’arrête ; `api` et `worker` l’attendent | ponctuel |
| `postgres` | `mlbpp-postgres` | PostgreSQL 18 avec pgBackRest ; archive chaque segment WAL | 1 |
| `backup` | `mlbpp-postgres` | Sauvegardes planifiées de la base ; vérifie le dépôt pour les alertes | 1 |
| `files-backup` | `chrislusf/seaweedfs:4.59` | Copie continue des fichiers stockés vers le volume `files-backup` | 1 |
| `valkey` | `valkey/valkey:9.2-alpine` | Sessions, limites de débit, données de courte durée | 1 |
| `seaweedfs` | `chrislusf/seaweedfs:4.59` | Stockage compatible S3 des pièces jointes | 1 |
| `clamav` | `clamav/clamav:1.5` | Antivirus des pièces jointes | 1 |

Profils optionnels :

- `sso` : `keycloak` (sous `/auth`) et `keycloak-db-init`, qui crée sa base dans le PostgreSQL commun. Utile seulement pour la connexion SAML ou LDAP.
- `observability` : `alloy` (collecte journaux, traces et métriques), `loki` (journaux), `tempo` (traces), `prometheus` (métriques et règles d’alerte), `alertmanager` (envoie les alertes par email), `grafana` (tableaux de bord, sous `/grafana`).

Trois réseaux les séparent : `edge` (Traefik et ce qu’il expose), `backend` (les services et leurs données) et `storage`, sans accès vers l’extérieur, où les services internes du stockage de fichiers ne répondent qu’à `files-backup`. Les autres passent par son API S3, avec une clé.

Chaque conteneur tourne sans capacité Linux, ou avec les quelques-unes dont son démarrage a besoin (`cap_add` dans `compose.yaml`), et avec `no-new-privileges`. Les images sont figées par leur empreinte : pour en changer, modifiez ensemble l’étiquette et l’empreinte (`docker buildx imagetools inspect <image>:<étiquette>` la donne).

Les images du projet (`api`, `worker`, `mcp` : distroless ; `web` : nginx) tournent avec des utilisateurs non root, ne contiennent aucun secret et vérifient leur propre santé. Chacune a son SBOM.

## Fichiers du déploiement

| Fichier | Usage |
| --- | --- |
| `deploy/compose.yaml` | La stack de production, avec ses profils |
| `deploy/.env.example` | Toutes les variables, avec leur valeur par défaut : à copier en `deploy/.env` |
| `deploy/scripts/generate-secrets.sh` | Crée les fichiers secrets de `deploy/secrets/` |
| `deploy/scripts/restore.sh` | Restaure la base et les fichiers depuis leurs sauvegardes |
| `deploy/scripts/upgrade.sh`, `deploy/scripts/rollback.sh` | Déploient une version avec un point de restauration, et reviennent à la précédente |
| `deploy/scripts/environment.sh`, `deploy/environments/` | Déploient, vérifient et remettent en arrière un environnement depuis un poste de travail, par SSH |
| `deploy/observability/` | Configuration du profil `observability` : Alloy, Prometheus, règles d’alerte, tableaux de bord Grafana |
| `deploy/compose.local.yaml`, `deploy/compose.dev.yaml` | Développement seulement : la même stack construite depuis les sources, et l’environnement de développement |

## Volumes

| Volume | Contenu |
| --- | --- |
| `postgres-data` | Base de données |
| `pgbackrest-repo` | Sauvegardes de la base et WAL archivés |
| `seaweedfs-data` | Fichiers |
| `files-backup` | Sauvegarde des fichiers, et fichiers supprimés pendant leur durée de conservation |
| `backup-metrics` | État des sauvegardes, pour les alertes |
| `valkey-data` | Fichier append-only de Valkey |
| `clamav-db` | Signatures antivirus |
| `letsencrypt` | Certificats |
| `prometheus-data`, `alertmanager-data`, `loki-data`, `tempo-data`, `alloy-data`, `grafana-data` | Profil `observability` |

`docker compose down` les garde ; seul `down --volumes` les supprime. Docker les nomme d’après le projet Compose, `mlbpp` : `mlbpp_postgres-data` et ainsi de suite.
