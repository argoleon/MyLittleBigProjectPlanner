# Sauvegardes et restauration

[Guide d’exploitation](README.md) › Sauvegardes et restauration

Objectifs de la spécification (§19) : moins de 15 minutes de données perdues (RPO), service rétabli en moins de 4 heures (RTO). L’exercice de restauration vérifie les deux (plus bas).

## Ce qui est sauvegardé

| Quoi | Comment | Conservation |
| --- | --- | --- |
| Base de données | pgBackRest : WAL archivés en continu, sauvegardes complètes, différentielles et incrémentales planifiées (service `backup`) | `BACKUP_RETENTION_FULL` sauvegardes complètes (4, environ un mois), avec ce qui en dépend |
| Fichiers (pièces jointes, logos, exports) | Copiés dès leur écriture dans le volume `files-backup` (service `files-backup`) | Fichiers présents : toujours ; fichiers supprimés : `FILES_BACKUP_RETENTION_DAYS` (35 jours) |
| Secrets, `deploy/.env` | Par vous : copiez-les hors du serveur une fois, puis après chaque changement | |

Sans `pgbackrest_cipher_pass`, les sauvegardes de la base sont illisibles ; sans `data_encryption_key`, les membres en vérification en deux étapes ne peuvent plus se connecter après une restauration. Gardez les deux hors du serveur.

## Base de données

- **Archivage des WAL.** PostgreSQL archive chaque segment WAL dans le dépôt pgBackRest, au moins toutes les `POSTGRES_ARCHIVE_TIMEOUT` secondes (300). Une panne perd au plus le segment pas encore archivé, environ 5 minutes, et la base peut être restaurée à n’importe quel instant couvert par les sauvegardes.
- **Calendrier.** À `BACKUP_TIME` (UTC, 02:00) : une sauvegarde complète le `BACKUP_FULL_DAY` (dimanche), une différentielle (changements depuis la complète) les autres jours, et une incrémentale (changements depuis la dernière sauvegarde) toutes les `BACKUP_INCR_HOURS` heures entre les deux (6). Une première sauvegarde complète est prise au premier démarrage. Les sauvegardes plus anciennes et leurs WAL sont expirés après chaque sauvegarde.
- **Dépôt.** Chiffré (AES-256, clé `pgbackrest_cipher_pass`) et compressé, sur le volume `pgbackrest-repo`, sur la même machine. **Gardez-en une copie ailleurs** : mettez le volume sur un autre disque et copiez-le hors de la machine, ou utilisez un dépôt S3. Pour S3, renseignez `PGBACKREST_REPO1_TYPE=s3`, `PGBACKREST_REPO1_S3_BUCKET`, `PGBACKREST_REPO1_S3_ENDPOINT`, `PGBACKREST_REPO1_S3_REGION` et `PGBACKREST_REPO1_PATH` sur `postgres` et `backup` dans un fichier de surcharge, et passez les clés en fichiers secrets par `PGBACKREST_REPO1_S3_KEY_FILE` et `PGBACKREST_REPO1_S3_KEY_SECRET_FILE`.
- **Vérifier.**

  ```sh
  docker compose -f deploy/compose.yaml exec backup with-backup-secrets.sh pgbackrest --stanza=main info   # les sauvegardes
  docker compose -f deploy/compose.yaml exec backup backup-scheduler.sh check                              # le dépôt, maintenant
  ```

## Fichiers

Le service `files-backup` suit les changements du stockage et copie chaque fichier dans le volume `files-backup` dès son écriture. Un fichier supprimé ne disparaît pas tout de suite de la sauvegarde : une fois par jour, après `BACKUP_TIME`, les fichiers absents du stockage sont déplacés dans `deleted/<jour>/` du volume et gardés `FILES_BACKUP_RETENTION_DAYS` jours. Une base restaurée à n’importe quel instant de ses sauvegardes retrouve donc ses fichiers. Les archives d’organisations entières ([Exporter une organisation](organization-export.md)) font exception : une fois supprimées, elles quittent la sauvegarde.

Toutes les `FILES_BACKUP_CHECK_SECONDS` (300), le service écrit un fichier témoin dans le stockage et vérifie qu’il atteint la sauvegarde. Il passe en mauvaise santé quand le témoin n’est pas arrivé depuis 30 minutes.

Le volume est sur la même machine que le stockage : gardez-le sur un autre disque, ou copiez-le régulièrement hors de la machine, par exemple :

```sh
docker run --rm -v mlbpp_files-backup:/data:ro -v /mnt/offsite:/out alpine \
  tar -czf /out/files-backup-$(date +%F).tar.gz -C /data .
```

## Quand une alerte se déclenche

Avec le profil `observability`, les alertes de [Observabilité](observability.md#alertes) sont envoyées par email.

| Alerte | Premières vérifications |
| --- | --- |
| `BackupRepositoryUnavailable` | `backup-scheduler.sh check` (plus haut) affiche l’erreur de pgBackRest. Disque plein ou disparu, bucket S3 ou clés changés, `pgbackrest_cipher_pass` changé |
| `BackupFailed`, `BackupTooOld` | `docker compose -f deploy/compose.yaml logs backup`. Une fois la cause corrigée, prenez une sauvegarde à la main : `… exec backup with-backup-secrets.sh pgbackrest --stanza=main --type=full backup` |
| `WalArchivingFailing` | `docker compose -f deploy/compose.yaml logs postgres` : l’erreur de la commande d’archivage. Tant qu’elle dure, les WAL s’accumulent sur le disque de la base |
| `FilesBackupBehind`, `FilesBackupStopped` | `docker compose -f deploy/compose.yaml logs files-backup` ; place restante sur le volume `files-backup` ; `docker compose -f deploy/compose.yaml restart files-backup` |
| `…MetricsMissing`, `FilesBackupPruneLate` | Le service `backup` ou `files-backup` est arrêté ou bloqué : ses journaux, puis redémarrez-le |

## Restauration

`deploy/scripts/restore.sh` **remplace** la base et les fichiers de la stack par ceux des sauvegardes.

Sur la même machine, après une panne ou une erreur, lancez-le depuis le dossier de l’installation. Sur une nouvelle machine : installez la stack ([Installation](installation.md)) avec l’ancien `deploy/.env` et les anciens secrets, `pgbackrest_cipher_pass` avant tout, remettez les volumes `pgbackrest-repo` et `files-backup` (ou pointez vers le dépôt S3), puis lancez-le.

```sh
COMPOSE_FILE=deploy/compose.yaml deploy/scripts/restore.sh --yes                                    # la dernière transaction archivée
COMPOSE_FILE=deploy/compose.yaml deploy/scripts/restore.sh --target '2026-12-21 14:30:00+00' --yes  # un instant donné (UTC)
```

Avec des profils optionnels, renseignez aussi `COMPOSE_PROFILES` (par exemple `COMPOSE_PROFILES=sso,observability`), pour que leurs services redémarrent à la fin. Le script :

1. vérifie que les sauvegardes sont lisibles, puis arrête les services ;
2. restaure la base (à l’instant visé, s’il est donné) et attend que PostgreSQL ait rejoué les WAL archivés ;
3. recrée le stockage et y recopie les fichiers depuis leur sauvegarde, supprimés compris ;
4. vérifie que chaque fichier que nomme la base restaurée est dans le stockage, avec sa taille, et retire les fichiers qu’elle ne nomme pas (écrits après l’instant visé). Il s’arrête en erreur, en les listant, si un fichier manque ;
5. démarre la stack, affiche le temps pris, et prend une sauvegarde complète de la base restaurée (`--no-backup` pour l’éviter).

La vérification des fichiers tourne aussi seule, en lecture, à tout moment : `docker compose -f deploy/compose.yaml run --rm storage-check`.

## Exercice de restauration

Une restauration n’est sûre qu’une fois essayée. Faites l’exercice sur une installation de test, jamais sur celle de production : il **remplace les données**.

L’exercice du projet (`just restore-drill`, dans une copie de développement) restaure une stack deux fois, comme sur une nouvelle machine : à un instant donné, puis à la dernière transaction après l’arrêt brutal de PostgreSQL et la suppression de son volume. Il compare les données perdues et le temps pris aux objectifs. Mesuré sur le jeu de données du test de charge (300 000 tickets, une base de 1,1 Go) : environ une minute par restauration, 60 secondes de données perdues. Détails dans [Restore drill](../../en/developer-guide/restore-drill.md) (en anglais).

Sur votre propre installation, restaurez les sauvegardes de production sur une machine de test une fois par trimestre, chronométrez, et vérifiez quelques tickets et pièces jointes.
