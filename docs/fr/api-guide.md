# Guide de l'API publique

My Little Big Project Planner a une API REST : l'interface web l'utilise pour tout ce qu'elle fait, une intégration peut donc faire de même. Ce guide explique comment l'appeler : authentification, scopes, pagination, sélection des champs, idempotence, ETag, erreurs, limites de débit et opérations de masse, avec pour finir une extraction BI. Spécification §15.

Chaque opération est décrite dans le **contrat OpenAPI** servi par votre instance :

- `https://<votre organisation>/api/v1/openapi.json` : le contrat (OpenAPI 3.1), pour générer un client ou l'importer dans un outil ;
- `https://<votre organisation>/api/v1/docs/` : la documentation interactive, où essayer chaque opération. Elle est servie par l'API elle-même et ne charge rien d'ailleurs.

Les exemples utilisent `curl` et `jq`, avec deux variables : `MLBPP_URL`, l'adresse de votre organisation (par exemple `https://acme.planner.example.com`), et `MLBPP_TOKEN`, un jeton d'API. Ils sont exécutés tels quels par l'intégration continue du projet, sur une vraie API.

## Versions et compatibilité

L'API est versionnée dans son chemin : `/api/v1`. Au sein d'une version majeure, elle ne fait que grandir :

- des opérations, champs, paramètres et codes d'erreur peuvent être **ajoutés** : ignorez les champs que vous ne connaissez pas, et acceptez des valeurs inconnues dans les énumérations des réponses (un nouveau `code` d'erreur, une nouvelle catégorie de statut) ;
- ce qui disparaît est d'abord marqué `deprecated` dans le contrat, avec une date `x-sunset`, et annoncé dans les notes de version. Il n'est retiré qu'après cette date, dans une version ultérieure.

Un contrôle de l'intégration continue compare chaque changement au contrat de la dernière version publiée et refuse tout autre retrait.

## Authentification

| Usage | Identifiant |
| --- | --- |
| Scripts, intégrations d'une personne | Jeton d'API personnel, créé dans **Mon compte › Tokens d’API personnels** |
| Automatisations de l'organisation | Jeton d'un compte de service, créé par un administrateur dans **Administration › Comptes de service** |
| Applications tierces, clients MCP | OAuth 2.1 (code d'autorisation avec PKCE) ; le serveur est décrit à `/.well-known/oauth-authorization-server` |
| L'interface web | Cookie de session, avec un jeton CSRF |

Un jeton est envoyé dans l'en-tête `Authorization`, à l'adresse de sa propre organisation :

```sh
curl --silent --show-error --fail-with-body \
  -H "Authorization: Bearer $MLBPP_TOKEN" \
  "$MLBPP_URL/api/v1/me" | jq '{name, email}'
```

Un jeton expire toujours (son dernier jour est choisi à sa création) et peut être révoqué à tout moment. Il agit avec les permissions de son propriétaire, restreintes à ses **scopes**. Un jeton invalide, expiré ou révoqué reçoit `401` avec le code `token.invalid`. `GET /api/v1/me/token` indique ce qu'est le jeton de la requête : son type, ses scopes, son expiration et son organisation.

Un client MCP demande son jeton avec la ressource `$MLBPP_URL/mcp`, l'adresse du serveur MCP : un tel jeton fonctionne aussi sur l'API, et ses modifications apparaissent dans l'historique comme faites via MCP.

### Scopes

| Scope | Donne accès à |
| --- | --- |
| `tickets:read`, `tickets:write` | Tickets, commentaires, pièces jointes, liens, recherche, filtres enregistrés, tableaux, sprints, versions, opérations de masse |
| `projects:read`, `projects:write` | La hiérarchie des portefeuilles, programmes et projets, et ses agrégats |
| `workload:read`, `workload:write` | Ressources, équipes, calendriers, absences, affectations, charge, séries récurrentes, Gantt |
| `time:read`, `time:write` | Temps passés |
| `dashboards:read`, `dashboards:write` | Tableaux de bord et leurs gadgets |
| `notifications:read`, `notifications:write` | Notifications et leurs préférences |
| `admin` | Membres, groupes, rôles, droits, configurations de projet, portails, politique d'authentification (administrateurs du tenant seulement) |

Un scope d'écriture donne aussi la lecture de sa famille. Chaque opération du contrat indique les scopes qu'elle demande, à la fin de sa description. Un scope manquant reçoit `403` avec le code `insufficient_scope` ; une opération réservée à l'interface web (mots de passe, vérification en deux étapes, sessions, les jetons eux-mêmes) reçoit `403` avec `session_required`.

## Requêtes et réponses

Les corps sont en JSON (`Content-Type: application/json`). Les dates de planification sont des dates locales (`2026-11-16`), les instants sont en UTC (`2026-11-16T08:30:00Z`), les identifiants sont des UUID. Les libellés sont dans la langue de l'en-tête `Accept-Language`, sinon dans celle de l'organisation ; les opérations sur les paramétrages renvoient aussi toutes les traductions (`labelTranslations`).

## Pagination

Les listes qui peuvent grandir sont paginées par un curseur opaque : `limit` (50 par défaut, 200 au plus) et `cursor`. Une page contient `items` et `nextCursor`, `null` sur la dernière page. Demandez la page suivante avec les mêmes paramètres et le curseur reçu :

```sh
cursor=""
while :; do
  page=$(curl --silent --show-error --fail-with-body -G \
    -H "Authorization: Bearer $MLBPP_TOKEN" \
    --data-urlencode "type=project" --data-urlencode "limit=50" \
    ${cursor:+--data-urlencode "cursor=$cursor"} \
    "$MLBPP_URL/api/v1/nodes")
  echo "$page" | jq -r '.items[] | "\(.key)\t\(.name)"'
  cursor=$(echo "$page" | jq -r '.nextCursor // empty')
  [ -n "$cursor" ] || break
done
```

Les curseurs sont opaques : ne les construisez pas et ne les conservez pas, leur contenu peut changer d'une version à l'autre. Quelques petites listes (les commentaires d'un ticket, les versions d'un projet, les membres d'une équipe…) sont renvoyées entières ; le contrat dit lesquelles.

## Sélection des champs

Tout `GET` qui renvoie du JSON accepte `fields`, les champs à renvoyer séparés par des virgules : de la ressource, ou de chaque élément d'une liste ou des `items` d'une page. Un nom inconnu reçoit `400` avec le code `invalid_query`, pour qu'une faute de frappe ne passe pas inaperçue :

```sh
curl --silent --show-error --fail-with-body -G \
  -H "Authorization: Bearer $MLBPP_TOKEN" \
  --data-urlencode "type=project" --data-urlencode "fields=id,key,name" \
  "$MLBPP_URL/api/v1/nodes" | jq '.items[0]'
```

## Recherche

`POST /api/v1/search` trouve des tickets avec le langage de requête de l'interface, et les parcourt de la même façon : `query`, `fields` (les champs de chaque ticket ; `id` vient toujours), `expand` (`parent` : le ticket sous lequel chacun se trouve), `limit` (100 au plus) et `cursor`. La première page donne aussi `total`, le nombre de tickets trouvés. `GET /api/v1/projects/{key}/options` liste les clés qu'une requête peut utiliser dans un projet : types, statuts, transitions, champs et leurs valeurs.

```sh
curl --silent --show-error --fail-with-body \
  -H "Authorization: Bearer $MLBPP_TOKEN" -H "Content-Type: application/json" \
  -d '{"query": "project = PLAT AND status IN (todo, in_progress) ORDER BY priority DESC", "fields": ["key", "summary", "priority"], "limit": 20}' \
  "$MLBPP_URL/api/v1/search" | jq '{total, first: .items[0]}'
```

## Créations et `Idempotency-Key`

Une création (`POST` répondant `201 Created`) accepte un en-tête `Idempotency-Key` : 1 à 255 caractères ASCII visibles, propres à cette création (un UUID, ou un identifiant de votre propre système). Quand vous ne savez pas si une requête est passée (délai dépassé, coupure réseau), renvoyez-la avec la même clé et le même corps : l'API renvoie la première réponse, avec l'en-tête `Idempotent-Replayed: true`, au lieu de créer un doublon. La clé est conservée 24 heures. La même clé avec une autre requête reçoit `422` (`idempotency_key.reused`) ; tant que la première requête est en cours, `409` (`idempotency_key.in_flight`).

```sh
type_id=$(curl --silent --show-error --fail-with-body \
  -H "Authorization: Bearer $MLBPP_TOKEN" \
  "$MLBPP_URL/api/v1/projects/PLAT/issue-form" | jq -r '.types[] | select(.key == "task") | .id')
for attempt in 1 2; do
  curl --silent --show-error --fail-with-body \
    -H "Authorization: Bearer $MLBPP_TOKEN" -H "Content-Type: application/json" \
    -H "Idempotency-Key: erp-order-2026-118" \
    -d "{\"typeId\": \"$type_id\", \"summary\": \"Renew the TLS certificates\"}" \
    "$MLBPP_URL/api/v1/projects/PLAT/issues" | jq -r '.key'
done
```

Les deux tentatives affichent la même clé : un seul ticket a été créé. Quelques créations se passent de l'en-tête parce qu'un rejeu ne peut rien dupliquer (un lien entre deux tickets, un nom de version, un rôle attribué : le rejeu reçoit `409`), ou parce qu'elles renvoient un secret affiché une seule fois (jetons, clients OAuth).

## Modifications et `ETag`

Une ressource qui change a une version : ses réponses portent un en-tête `ETag`, et la ressource sa `version`. La modifier ou la supprimer demande `If-Match` avec cet `ETag`, pour ne jamais écraser un changement que vous n'avez pas vu : sans lui, `428` (`precondition_required`) ; si la ressource a changé entre-temps, `412` (`precondition_failed`) : relisez-la, appliquez votre changement, renvoyez-le. `If-Match: *` saute le contrôle, à vos risques.

```sh
etag=$(curl --silent --show-error --fail-with-body --output /dev/null --dump-header - \
  -H "Authorization: Bearer $MLBPP_TOKEN" \
  "$MLBPP_URL/api/v1/issues/PLAT-1" | tr -d '\r' | awk 'tolower($1) == "etag:" {print $2}')
curl --silent --show-error --fail-with-body -X PATCH \
  -H "Authorization: Bearer $MLBPP_TOKEN" -H "Content-Type: application/json" \
  -H "If-Match: $etag" \
  -d '{"priority": "high"}' \
  "$MLBPP_URL/api/v1/issues/PLAT-1" | jq '{key, priority, version}'
# The same version again: the ticket changed since, 412.
curl --silent --show-error --output /dev/null --write-out '%{http_code}\n' -X PATCH \
  -H "Authorization: Bearer $MLBPP_TOKEN" -H "Content-Type: application/json" \
  -H "If-Match: $etag" \
  -d '{"priority": "low"}' \
  "$MLBPP_URL/api/v1/issues/PLAT-1"
```

Beaucoup de lectures acceptent aussi `If-None-Match` avec l'`ETag` que vous détenez, et répondent `304 Not Modified` quand rien n'a changé : le contrat cite `304` parmi leurs réponses. Quelques écritures se passent de `If-Match` parce qu'elles n'ont rien à perdre : poser ou retirer une relation (suivre un ticket, un membre d'une équipe), révoquer, remplacer un paramétrage ou un ordre en entier.

## Erreurs

Les erreurs suivent la RFC 9457 (Problem Details), en `application/problem+json` : `status`, `title`, un `code` stable à tester dans votre code (le schéma `ErrorCode` du contrat les liste tous, avec leur statut), un `detail` pour les personnes, et pour une saisie invalide les `errors` de chaque champ (`field`, `code`). Chaque réponse, erreur ou non, porte un `X-Request-Id` à donner aux administrateurs pour toute question sur une requête.

```sh
curl --silent --show-error \
  -H "Authorization: Bearer $MLBPP_TOKEN" \
  "$MLBPP_URL/api/v1/issues/PLAT-99999" | jq '{status, code, title}'
```

| Statut | Principaux codes |
| --- | --- |
| 400 | `validation_failed` (voir `errors`), `invalid_json`, `invalid_query`, `query.invalid` |
| 401 | `unauthenticated`, `token.invalid` |
| 403 | `insufficient_scope`, `session_required`, `permission.denied` |
| 404 | `not_found` : absent, ou invisible pour le propriétaire du jeton |
| 409 | un conflit avec l'état de la ressource (`node.archived`…) |
| 412, 428 | `precondition_failed`, `precondition_required` (voir ETag) |
| 422 | `idempotency_key.reused`, et les règles qui refusent une requête valide |
| 429 | `too_many_requests`, avec `Retry-After` |

## Limites de débit

Les requêtes sont comptées par minute (fenêtre glissante) : chaque jeton ou application OAuth (600 par défaut), et tous les jetons de l'organisation ensemble (son quota, 6 000 par défaut). Chaque réponse comptée dit où vous en êtes :

```sh
curl --silent --show-error --fail-with-body --output /dev/null --dump-header - \
  -H "Authorization: Bearer $MLBPP_TOKEN" \
  "$MLBPP_URL/api/v1/me" | grep -i '^ratelimit-'
```

`RateLimit-Limit` est la limite du compteur le plus proche de sa fin, `RateLimit-Remaining` ce qu'il en reste et `RateLimit-Reset` les secondes avant qu'il se libère. Au-delà d'une limite, l'API répond `429` (`too_many_requests`) avec `Retry-After`, en secondes : attendez ce délai avant de réessayer. Les administrateurs du tenant voient les limites en vigueur dans **Administration › Quotas**.

## Opérations de masse

`POST /api/v1/bulk-actions` change de nombreux tickets d'un coup : renseigner des champs (`modify`), passer une transition vers un statut (`transition`), ou les déplacer vers un autre projet (`move`). La sélection est une requête ou une liste d'identifiants de tickets ; l'action s'applique à chaque ticket que le propriétaire du jeton peut changer, et les autres sont signalés. Jusqu'à 100 tickets, la réponse est le compte rendu (`200`) ; au-delà, le travail se fait en arrière-plan (`202`) : suivez-le avec `GET /api/v1/bulk-actions/{id}` jusqu'à ce que son `status` soit `done`. Elle accepte `Idempotency-Key`.

```sh
curl --silent --show-error --fail-with-body \
  -H "Authorization: Bearer $MLBPP_TOKEN" -H "Content-Type: application/json" \
  -H "Idempotency-Key: triage-2026-11-30" \
  -d '{"selection": {"query": "project = PLAT AND priority = lowest"}, "action": {"kind": "modify", "priority": "low"}}' \
  "$MLBPP_URL/api/v1/bulk-actions" | jq '{status, total, counts}'
```

## Exemple : une extraction BI

Les outils de BI lisent les données par l'API, jamais dans la base, pour que chaque organisation ne voie jamais que les siennes. Ce script exporte tous les tickets d'un projet dans un fichier CSV, par pages de 100, avec seulement les champs utiles. Un jeton avec `tickets:read` suffit.

```sh
echo '"key","summary","status","priority","assignee","updated"' > tickets.csv
cursor=""
while :; do
  request=$(jq -n --arg cursor "$cursor" '{
    query: "project = PLAT ORDER BY key",
    fields: ["key", "summary", "status", "priority", "assignee", "updatedAt"],
    limit: 100
  } + (if $cursor == "" then {} else {cursor: $cursor} end)')
  page=$(curl --silent --show-error --fail-with-body \
    -H "Authorization: Bearer $MLBPP_TOKEN" -H "Content-Type: application/json" \
    -d "$request" "$MLBPP_URL/api/v1/search")
  echo "$page" | jq -r '.items[] | [.key, .summary, .status.label, .priority, (.assignee.name // ""), .updatedAt] | @csv' >> tickets.csv
  cursor=$(echo "$page" | jq -r '.nextCursor // empty')
  [ -n "$cursor" ] || break
done
wc -l < tickets.csv
```

Le langage de requête choisit ce qu'il faut extraire (`updated >= -1d` pour les seuls changements de la veille, par exemple), et le curseur garde l'extraction cohérente d'une page à l'autre. Attention aux limites de débit : une page de 100 tickets compte pour une requête.
