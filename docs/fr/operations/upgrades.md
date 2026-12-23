# Mises à jour

[Guide d’exploitation](README.md) › Mises à jour

Chaque version est étiquetée `vX.Y.Z` et publie ses images avec le même numéro. Ses notes, sur la page des versions (releases) GitHub du projet, listent les changements, les nouvelles variables et ce qu’il faut faire à la main.

## Ce qui se passe pendant une mise à jour

- Le service `migrate` applique les migrations de la base de la nouvelle version avant que `api` et `worker` ne démarrent. Les migrations ne vont que vers l’avant : aucune commande ne les annule. Pour revenir en arrière, on restaure la sauvegarde prise juste avant (plus bas).
- Les services redémarrent : comptez une interruption d’une minute environ. Planifiez la mise à jour hors des heures de travail.
- Les volumes de données, les secrets et `deploy/.env` restent tels quels.

## Procédure

`deploy/scripts/upgrade.sh VERSION` fait les étapes 2, 3 et 5 à 7, et écrit `MLBPP_VERSION` ; les nouvelles variables de l’étape 4 restent à vous, avant de le lancer. Il note le point de restauration, et `just deploy` le lance depuis un poste de travail : voir [Environnements](environments.md). À la main :

1. **Lisez les notes de version** de chaque version entre la vôtre et la nouvelle.
2. **Prenez une sauvegarde complète et notez l’heure** (UTC). C’est le point de retour :

   ```sh
   date -u '+%Y-%m-%d %H:%M:%S+00'
   docker compose -f deploy/compose.yaml exec backup \
     with-backup-secrets.sh pgbackrest --stanza=main --type=full backup
   ```

3. **Récupérez les fichiers du déploiement de la nouvelle version**, dans le dossier de l’installation :

   ```sh
   git fetch --tags
   git checkout v0.18.0
   ```

4. **Comparez les variables** : `git diff v0.17.0 v0.18.0 -- deploy/.env.example` montre les nouvelles. Ajoutez celles qui vous servent dans `deploy/.env`, et renseignez `MLBPP_VERSION=v0.18.0`.
5. **Créez les nouveaux secrets**, si la version en ajoute : `deploy/scripts/generate-secrets.sh` ne crée que les fichiers manquants.
6. **Téléchargez et démarrez**, avec les mêmes profils qu’avant :

   ```sh
   docker compose -f deploy/compose.yaml pull
   docker compose -f deploy/compose.yaml up -d --wait
   ```

7. **Vérifiez** : `https://<MLBPP_DOMAIN>/api/v1/ping` donne la nouvelle version, chaque service est `healthy` (`docker compose -f deploy/compose.yaml ps`), et `docker compose -f deploy/compose.yaml logs migrate` se termine sans erreur.

Si `migrate` échoue, `api` et `worker` ne démarrent pas et les données précédentes ne sont pas touchées : son journal nomme la migration et l’erreur. Corrigez la cause (place disque, par exemple) et relancez `up -d --wait`, ou revenez en arrière.

## Revenir à la version précédente

Les migrations de la nouvelle version ont pu changer la base, que la version précédente ne connaît pas. Revenir en arrière, c’est donc restaurer la sauvegarde prise à l’étape 2. `deploy/scripts/rollback.sh --yes` le fait pour le dernier déploiement d’`upgrade.sh` ([Environnements](environments.md#revenir-en-arrière)). À la main :

```sh
git checkout v0.17.0                # et MLBPP_VERSION=v0.17.0 dans deploy/.env
docker compose -f deploy/compose.yaml pull
COMPOSE_FILE=deploy/compose.yaml deploy/scripts/restore.sh --target '<heure notée à l’étape 2>' --yes
```

Ce qui a été écrit entre la mise à jour et la restauration est perdu. Voir [Sauvegardes et restauration](backup-and-restore.md#restauration).

## Plusieurs versions d’un coup

Passez d’une version à la suivante, ou directement à la dernière : les migrations de chaque version intermédiaire s’appliquent dans l’ordre, en un seul `migrate`. Si une version ne doit pas être sautée, ses notes le disent.
