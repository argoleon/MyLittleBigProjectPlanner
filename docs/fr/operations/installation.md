# Installation

[Guide d’exploitation](README.md) › Installation

## Prérequis

- Un serveur Linux avec Docker Engine et Docker Compose v2.24 ou plus récent (`docker compose version`), et git.
- Les ports 80 et 443 joignables par les utilisateurs, et par Let’s Encrypt pour le certificat.
- Un enregistrement DNS qui fait pointer le domaine (et ses sous-domaines, en mode multi-organisation) vers le serveur.
- Un serveur SMTP pour envoyer les emails (invitations, réinitialisations de mot de passe, notifications).
- Taille : le test de charge de la spécification (§19 : 1 000 membres, 300 000 tickets, tous les objectifs de temps de réponse tenus) a tourné sur 6 processeurs et 12 Go de mémoire, pour toute la stack et le générateur de charge ensemble. Prévoyez au moins 4 processeurs, 8 Go et 50 Go de disque pour quelques centaines de membres, plus la place des pièces jointes et de leur sauvegarde. Gardez les sauvegardes sur un autre disque ou hors de la machine (voir [Sauvegardes et restauration](backup-and-restore.md)).

## 1. Récupérer les fichiers du déploiement

Prenez les fichiers de la version à installer, et fixez la même version des images :

```sh
git clone --branch v0.17.0 --depth 1 https://github.com/argoleon/MyLittleBigProjectPlanner.git mlbpp
cd mlbpp
```

Toutes les commandes ci-dessous se lancent depuis ce dossier.

## 2. Variables

```sh
cp deploy/.env.example deploy/.env
```

Puis modifiez `deploy/.env`. Renseignez au moins :

| Variable | Valeur |
| --- | --- |
| `MLBPP_DOMAIN` | Le nom de domaine, par exemple `planner.example.org` |
| `MLBPP_VERSION` | La version, par exemple `v0.17.0`, plutôt que `latest` |
| `ACME_EMAIL` | Contact du compte Let’s Encrypt |
| `MAIL_FROM` | Expéditeur des emails, par exemple `Planner <noreply@planner.example.org>` |
| `BOOTSTRAP_ADMIN_EMAIL` | Email du premier administrateur (étape 5) |

Toutes les autres variables ont une valeur par défaut. La [référence de configuration](configuration.md) les liste toutes.

**Une ou plusieurs organisations.** Par défaut (`TENANCY_MODE=single`), l’installation sert une seule organisation, quel que soit le nom d’hôte. Pour servir plusieurs organisations, un sous-domaine chacune (`acme.planner.example.org`), renseignez `TENANCY_MODE=multi`, `TENANT_BASE_DOMAIN=planner.example.org`, `PUBLIC_URL=https://{tenant}.planner.example.org` et `BOOTSTRAP_TENANT_SLUG` (la première organisation), et lisez « TLS » plus bas.

## 3. Secrets

```sh
deploy/scripts/generate-secrets.sh
```

Le script crée chaque fichier de `deploy/secrets/` avec des valeurs aléatoires, sans jamais écraser un fichier existant. Pour utiliser vos propres valeurs, écrivez les fichiers avant. Les secrets sont montés dans les conteneurs comme fichiers (`/run/secrets/…`) ; aucun n’apparaît dans le fichier compose, dans les images ou dans `docker inspect`.

| Fichier | Contenu |
| --- | --- |
| `postgres_password` | Mot de passe du superutilisateur PostgreSQL |
| `mlbpp_owner_password`, `mlbpp_app_password` | Mots de passe du rôle propriétaire (migrations) et du rôle d’exécution |
| `database_url`, `database_migration_url` | `postgres://mlbpp_app:<mot de passe>@postgres:5432/mlbpp`, et la même avec `mlbpp_owner` |
| `pgbackrest_cipher_pass` | Clé de chiffrement des sauvegardes. **Gardez-en une copie hors du serveur** : sans elle, aucune restauration n’est possible |
| `data_encryption_key` | Clé qui chiffre les secrets stockés en base (vérification en deux étapes, secrets des fournisseurs d’identité, jetons des sources d’imports). **Gardez-en une copie avec les sauvegardes** : sans elle, les membres en vérification en deux étapes ne peuvent plus se connecter |
| `valkey_password`, `valkey_url` | Mot de passe de Valkey, et son URL pour les services |
| `s3_access_key`, `s3_secret_key`, `seaweedfs_s3_config` | Clés du stockage des pièces jointes, et la liste des identités du stockage faite de ces clés |
| `bootstrap_admin_password` | Mot de passe du premier administrateur, 12 caractères ou plus. Changez-le une fois connecté |
| `smtp_url` | Serveur SMTP : `smtp://hôte:587?tls=required` (STARTTLS) ou `smtps://hôte:465`, avec le compte dans l’URL si le serveur en demande un. **Le script écrit une valeur provisoire : remplacez-la** |
| `keycloak_db_password`, `keycloak_admin_password` | Profil `sso` |
| `grafana_admin_password` | Profil `observability` (utilisateur `admin`) |

Copiez dès maintenant `pgbackrest_cipher_pass` et `data_encryption_key` en lieu sûr, par exemple dans un gestionnaire de mots de passe.

## 4. Démarrer

```sh
docker compose -f deploy/compose.yaml up -d --wait
```

Le premier démarrage prend quelques minutes : les images sont téléchargées et ClamAV récupère ses signatures. `--wait` rend la main quand tous les services sont en bonne santé. `docker compose -f deploy/compose.yaml ps` montre leur état.

## 5. Première organisation et administrateur

Au premier démarrage, le service `migrate` crée le schéma de la base, puis la première organisation (`TENANT_DEFAULT_SLUG`, `default`, en mode une organisation ; `BOOTSTRAP_TENANT_SLUG` en mode multi-organisation) et son administrateur `BOOTSTRAP_ADMIN_EMAIL`. Ce compte est aussi le **super administrateur de la plateforme**. Connectez-vous sur `https://<MLBPP_DOMAIN>` avec cet email et le mot de passe de `deploy/secrets/bootstrap_admin_password`, puis changez le mot de passe dans Mon compte.

Plus rien n’est créé dès qu’un super administrateur existe : les démarrages suivants ne changent rien.

- **Membres.** L’administrateur invite les membres dans Administration › Membres (voir [Membres et connexion](members-and-sign-in.md)). `api add-member` ajoute un membre interne en ligne de commande, pour des scripts, ou quand aucun e-mail ne peut être envoyé. Il lit le mot de passe (12 caractères ou plus) sur l’entrée standard, pour qu’il n’apparaisse jamais dans l’historique du shell :

  ```sh
  docker compose -f deploy/compose.yaml exec -T api /usr/local/bin/api \
    add-member default alice@example.org "Alice Martin" --role tenant_admin
  ```

  Tapez le mot de passe, puis Entrée.
- **Organisations** (mode multi-organisation). Le super administrateur les gère dans **Plateforme** › **Organisations**, ou par l’API (`/api/v1/platform/tenants`) : en créer une avec sa langue, son fuseau horaire, sa capacité par défaut, sa tolérance de surcharge et ses quotas, les modifier, ou en supprimer une. Une nouvelle organisation n’a aucun membre : sur sa page, **Premier admin** en invite un par e-mail, avec un lien valable 7 jours où cette personne choisit son mot de passe. L’invitation peut être renvoyée, ou envoyée à une autre adresse, tant que l’organisation n’a pas d’administrateur actif, qui gère ensuite ses membres. Une suppression se confirme en tapant le nom de l’organisation (son identifiant, ou slug, par l’API). L’organisation cesse aussitôt de répondre, puis le worker supprime toutes ses données en arrière-plan, avec les comptes qui n’appartenaient qu’à elle.

## 6. Vérifier l’installation

- `https://<MLBPP_DOMAIN>/` affiche la page de connexion, avec un certificat valide.
- `https://<MLBPP_DOMAIN>/api/v1/ping` répond `{"status":"ok","version":"…"}`.
- Invitez-vous comme membre : l’email d’invitation arrive, ce qui vérifie le serveur SMTP. Tant que `smtp_url` n’est pas bon, les emails attendent dans la file des tâches et le worker journalise les échecs.
- `docker compose -f deploy/compose.yaml ps` : chaque service est `healthy`, `backup` et `files-backup` compris (la première sauvegarde de la base est prise au premier démarrage).

## TLS

Traefik obtient un certificat Let’s Encrypt pour `MLBPP_DOMAIN` (défi TLS-ALPN sur le port 443), le renouvelle, et redirige HTTP vers HTTPS.

En mode multi-organisation, les routes répondent aussi sur `*.MLBPP_DOMAIN`, mais ce défi ne peut pas délivrer de certificat générique (wildcard) : configurez dans Traefik un défi DNS pour votre fournisseur DNS, ou fournissez votre propre certificat générique. `MLBPP_HOST_RULE` remplace au besoin la règle d’hôte de chaque route.

Un proxy placé devant Traefik doit conserver l’en-tête `Host` : les liens des pièces jointes sont signés pour lui. L’adresse du client est la dernière entrée de `X-Forwarded-For`, que Traefik renseigne : n’exposez jamais le service `api` sans Traefik.

## Profils optionnels

Ajoutez le profil à **chaque** commande `docker compose`, `up` et `down` compris.

- **`sso`**, pour la connexion SAML ou LDAP / Active Directory via Keycloak (sous `/auth`) : `docker compose -f deploy/compose.yaml --profile sso up -d --wait`. Voir [Membres et connexion](members-and-sign-in.md). Les fournisseurs OIDC (Entra ID, Google, Okta…) n’ont besoin d’aucun profil.
- **`observability`**, pour les journaux, traces, métriques, tableaux de bord et alertes : renseignez `OTEL_EXPORTER_OTLP_ENDPOINT=http://alloy:4318` et `ALERT_EMAIL_TO` dans `deploy/.env`, puis `docker compose -f deploy/compose.yaml --profile observability up -d --wait`. Grafana répond sur `https://<MLBPP_DOMAIN>/grafana` (utilisateur `admin`, mot de passe dans `deploy/secrets/grafana_admin_password`). Voir [Observabilité](observability.md).
