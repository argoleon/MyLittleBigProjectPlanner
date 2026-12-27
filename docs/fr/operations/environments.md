# Environnements

[Guide d’exploitation](README.md) › Environnements

Le projet a deux environnements, chacun sur sa machine, installée comme dans [Installation](installation.md) :

- **Recette** fait tourner les versions candidates de la prochaine version, pour la campagne de recette des utilisateurs clés.
- **Production** ne fait tourner que des versions publiées.

Les deux se déploient, se vérifient et se remettent en arrière depuis un poste de travail, avec trois recettes `just`. Elles lancent sur la machine, par SSH, les scripts de `deploy/scripts/`, et vérifient l’environnement depuis l’extérieur, comme un navigateur.

## Versions et versions candidates

Une branche de version (`release/X.Y.Z`) reçoit une étiquette `vX.Y.Z-rc.N` pour chaque construction à recetter : `rc.1` d’abord, puis une nouvelle candidate pour chaque lot de corrections. Le workflow de publication teste et publie ses images, `ghcr.io/argoleon/mlbpp-*:vX.Y.Z-rc.N`, avec leurs SBOM, et ne les étiquette jamais `latest`. Quand la réunion de go/no-go décide go, la version est fusionnée dans `main` et étiquetée `vX.Y.Z` : c’est elle que la production fait tourner.

L’API d’une candidate répond la version `X.Y.Z` (`/api/v1/ping`) : ce sont les images et `deploy/.env` qui disent quelle candidate tourne.

## Préparer un environnement

**Sur la machine**, une fois :

1. Installer la stack comme dans [Installation](installation.md) : le clone du dépôt, `deploy/.env`, `deploy/secrets/`. `MLBPP_VERSION` est ensuite écrit par chaque déploiement.
2. Donner à l’utilisateur SSH des déploiements le droit de lancer `docker` et d’écrire dans le dossier d’installation.
3. En recette, faire pointer le menu d’aide vers la branche de version, dont l’étiquette n’existe pas encore : `HELP_URL=https://github.com/argoleon/MyLittleBigProjectPlanner/blob/release/{version}/docs/{lang}/user-guide/README.md`.
4. La production devrait faire tourner le profil `observability`, pour les alertes (voir [Observabilité](observability.md)).

**Sur le poste de travail**, copier `deploy/environments/example.conf` en `deploy/environments/acceptance.conf` et `production.conf` (non versionnés), et les remplir :

| Variable | Valeur |
| --- | --- |
| `MLBPP_SSH` | La destination SSH : `utilisateur@hôte`, ou un `Host` de `~/.ssh/config` |
| `MLBPP_DIR` | Le dossier d’installation sur la machine, par exemple `/srv/mlbpp` |
| `MLBPP_URL` | L’adresse de l’installation, par exemple `https://planner.example.org` |
| `COMPOSE_PROFILES` | Les profils optionnels qu’elle fait tourner, par exemple `observability` |

Aucun secret n’y figure : SSH utilise vos clés, et chaque machine garde ses propres `deploy/.env` et `deploy/secrets/`.

## Déployer

```sh
just deploy acceptance v0.17.0-rc.1
```

Sur la machine, `deploy/scripts/upgrade.sh` de cette version suit la [procédure de mise à jour](upgrades.md#procédure) :

1. Quand la stack tourne, une sauvegarde complète, puis le **point de restauration** : l’heure qui la suit.
2. Les fichiers de déploiement de la version (checkout de son étiquette), `MLBPP_VERSION` dans `deploy/.env`, les secrets que la version ajoute.
3. Téléchargement des images et démarrage. La commande échoue sauf si chaque service est sain et que les migrations sont passées.

Chaque déploiement est une ligne de `deploy/deployments.log` sur la machine : heure, version précédente, nouvelle version, point de restauration. La vérification ci-dessous suit.

## Vérifier

```sh
just env-check acceptance           # la version déployée
just env-check production v0.17.0   # une version donnée
```

Depuis le poste de travail, elle vérifie :
- chaque service démarré et sain (`migrate` terminé avec le code 0), sur les images de la version ;
- l’API qui répond cette version ;
- l’application et le portail servis avec leurs en-têtes de sécurité et un certificat valide ;
- l’API qui demande une session ;
- les points de santé qui ne sont pas publics ;
- HTTP redirigé vers HTTPS.

`just compose-test` fait la même vérification sur la stack locale (`deploy/environments/local.conf`).

## Revenir en arrière

```sh
just rollback acceptance
```

Elle demande une confirmation. Sur la machine, `deploy/scripts/rollback.sh` revient à la version d’avant le dernier déploiement :
- ses fichiers de déploiement et ses images ;
- la base et les fichiers restaurés au point de restauration noté alors, avec [`restore.sh`](backup-and-restore.md#restauration).

**Ce qui a été écrit depuis le point de restauration est perdu.** Le script affiche le temps qu’il a pris. Un retour en arrière ne se défait pas, et une première installation n’a rien vers quoi revenir : déployez plutôt une version.

### Répétition

Avant la mise en production, le retour en arrière se répète en recette, et sa durée est notée dans la liste de contrôle de mise en production :
1. Déployer la candidate `rc.N` par-dessus `rc.N-1`, avec les données de recette en place.
2. Lancer `just rollback acceptance`, et noter le temps affiché.
3. Vérifier que `rc.N-1` tourne avec ses données.
4. Redéployer `rc.N`.

## Sans poste de travail

Sur la machine elle-même, depuis le dossier d’installation :

```sh
git fetch --tags && git checkout v0.17.0 && deploy/scripts/upgrade.sh v0.17.0
deploy/scripts/rollback.sh --yes
```

Avec les profils dans `COMPOSE_PROFILES`, comme pour toute commande `docker compose`.
