# Montée en charge et pièces jointes

[Guide d’exploitation](README.md) › Montée en charge et pièces jointes

## Plus d’instances

```sh
docker compose -f deploy/compose.yaml up -d --wait --scale api=3 --scale worker=2
```

Traefik trouve les nouvelles instances, vérifie leur santé et répartit les requêtes entre elles. Les services `api`, `worker`, `mcp` et `web` ne gardent aucun état : les sessions sont dans Valkey, les tâches dans PostgreSQL. Les workers prennent les tâches avec `SKIP LOCKED`, si bien qu’autant de workers que voulu tournent sans faire deux fois une tâche. Repassez les mêmes options `--scale` à chaque `up` suivant, sinon Compose revient à une instance.

Chaque instance d’`api` ou de `worker` ouvre jusqu’à `DATABASE_MAX_CONNECTIONS` connexions (10). PostgreSQL en accepte 100 : gardez le total en dessous, ou placez un regroupeur de connexions (PgBouncer) devant PostgreSQL.

Sur une seule machine, ce sont en général les processeurs qui limitent avant le nombre d’instances : dans le test de charge de la spécification, PostgreSQL en utilisait la plupart. Voir [les tests de charge](../../en/developer-guide/load-tests.md) (en anglais) pour les mesures.

## Pièces jointes

Les fichiers joints aux tickets sont dans SeaweedFS, un stockage compatible S3 (volume `seaweedfs-data`) ; la base garde ce qui les décrit.

- **Envoi et téléchargement.** Les navigateurs envoient et récupèrent les fichiers par des liens signés, jamais par l’API. Les liens sont des chemins sur l’adresse qu’utilise le navigateur, `/mlbpp-attachments/…` (`S3_BUCKET`), signés pour cet hôte : Traefik envoie ce préfixe à SeaweedFS, qui vérifie chaque signature et refuse les requêtes anonymes. Un proxy placé devant Traefik doit conserver l’en-tête `Host`. Les fichiers sont toujours servis en téléchargement, avec des en-têtes qui les empêchent de s’exécuter sur l’adresse de l’application.
- **Antivirus.** Le worker envoie chaque fichier à ClamAV ; un fichier n’est téléchargeable qu’une fois jugé sain, et le contenu d’un fichier infecté est supprimé. À son premier démarrage, ClamAV télécharge ses signatures (quelques minutes) : les fichiers restent « Analyse en cours » en attendant, puis sont analysés.
- **Limites.** `ATTACHMENT_MAX_BYTES` (50 Mo par défaut, 100 Mo au plus) et le quota de stockage de chaque organisation, fixé par le super administrateur, sont vérifiés avant le début d’un envoi. Le même fichier envoyé deux fois dans une organisation n’est stocké qu’une fois.
- **Sauvegarde.** Le service `files-backup` copie chaque fichier dès son écriture : voir [Sauvegardes et restauration](backup-and-restore.md).

## Un autre stockage S3

Pour garder les fichiers dans un autre stockage compatible S3, renseignez `S3_ENDPOINT`, `S3_BUCKET`, `S3_REGION` et les clés sur `api`, `worker` et `storage-check` dans un fichier de surcharge, et faites envoyer `/<S3_BUCKET>/` vers ce stockage par le proxy inverse, en conservant l’en-tête `Host`. Le service `files-backup` ne copie que SeaweedFS : sauvegardez l’autre stockage avec ses propres outils, en gardant les fichiers supprimés au moins aussi longtemps que les sauvegardes de la base.
