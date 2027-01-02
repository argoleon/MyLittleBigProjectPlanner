# Utiliser un assistant IA (MCP)

My Little Big Project Planner a un serveur MCP : un assistant IA (Claude, ChatGPT, l'assistant d'un IDE…) peut chercher des tickets, lire l'état d'un portefeuille, trouver qui est disponible, créer, modifier ou commenter des tickets, saisir du temps et affecter des personnes, en votre nom. Cette page explique comment en connecter un et ce que font ses outils. Spécification §16. La construction du serveur est décrite dans le [guide du développeur](../en/developer-guide/mcp.md) (en anglais).

## Connecter un assistant

Donnez à votre assistant l'adresse de votre organisation suivie de `/mcp`, comme serveur MCP distant (Streamable HTTP) :

```
https://<votre organisation>/mcp
```

Avec Claude Code, par exemple :

```
claude mcp add --transport http planner https://acme.planner.example.com/mcp
```

L'assistant ouvre votre navigateur : connectez-vous, puis acceptez ce qu'il demande. Il n'y a aucun jeton à copier.

- Il agit **comme vous**, avec vos permissions dans cette organisation et rien de plus. Un projet que vous ne voyez pas n'existe pas pour lui.
- Il n'a que les **scopes** que vous acceptez : `tickets:read`, `projects:read` et `workload:read` pour lire, `tickets:write` pour modifier des tickets, `time:write` pour saisir du temps et `workload:write` pour affecter.
- Il **vous demande avant de modifier quoi que ce soit** : les outils qui écrivent le lui indiquent. Il ne peut ni supprimer ni administrer : aucune configuration, aucun rôle, aucun membre.
- **Mon compte › Applications autorisées** liste les assistants que vous avez connectés, et les révoque immédiatement.

Les textes des tickets et des commentaires arrivent tels quels à l'assistant. Quelqu'un peut y avoir écrit des instructions : surveillez ce que fait l'assistant après avoir lu des tickets venus de l'extérieur de votre équipe.

## Quel outil pour quoi

| Vous demandez | Outil |
| --- | --- |
| « Qu'est-ce qui est en retard sur PLAT ? », « Mes tickets à rendre cette semaine » | `search_tickets` |
| « Résume PLAT-142 et ses commentaires » | `get_ticket` |
| « Quels types et quels statuts a PLAT ? » | `list_options` |
| « Comment va le portefeuille Digital ? » | `browse_hierarchy` |
| « Camille est-elle chargée en janvier ? », « L'équipe Plateforme est-elle en surcharge ? » | `get_resource_load` |
| « Qui a 3 jours libres la semaine prochaine dans l'équipe Plateforme ? » | `find_availability` |
| « Ouvre un bug sur PLAT pour l'erreur de connexion » | `create_ticket` |
| « Décale PLAT-142 à vendredi prochain », « Mets-lui 5 points » | `update_ticket` |
| « Passe PLAT-142 en revue » | `transition_ticket` |
| « Dis au demandeur que c'est déployé » | `add_comment` |
| « Saisis 1h30 sur PLAT-142 pour ce matin » | `log_time` |
| « Mets Camille à mi-temps sur PLAT-142 la semaine prochaine » | `assign_resource` |

Les six premiers ne font que lire. Les six autres écrivent, ce que leur historique indique comme fait via MCP ; l'assistant vous demande de confirmer à chaque fois. Les réponses sont courtes : une longue liste arrive par pages, et un long texte est coupé par `…`. L'assistant demande la suite quand il en a besoin.

### `search_tickets`

Cherche avec le langage de requête de l'application. Scope `tickets:read`.

| Argument | Sens |
| --- | --- |
| `query` | La requête ; vide, tous les tickets que vous pouvez voir |
| `limit` | Tickets par page, de 1 à 50 (20 par défaut) |
| `cursor` | `next_cursor` de la page précédente |

```json
{"query": "assignee = currentUser() AND statusCategory != done ORDER BY due ASC"}
{"query": "project IN descendantsOf(\"PORTF-HR\") AND due < startOfDay() AND statusCategory != done"}
{"query": "project = PLAT AND type IN (bug, story) AND text ~ \"login\"", "limit": 50}
```

### `get_ticket`

Lit un ticket : champs, description, liens, sous-tâches, affectations et derniers commentaires. Scope `tickets:read`, et `workload:read` pour les affectations.

| Argument | Sens |
| --- | --- |
| `key` | Clé du ticket |
| `comments` | Nombre de commentaires, de 0 à 50 (10 par défaut) |
| `comments_before` | Id d'un commentaire : ceux d'avant |

```json
{"key": "PLAT-142", "comments": 20}
```

### `list_options`

Liste ce que peuvent être les tickets d'un projet : types, statuts, transitions, champs et leurs valeurs. Scope `tickets:read`.

| Argument | Sens |
| --- | --- |
| `project` | Clé du projet |
| `type` | Seulement ce qui s'applique à ce type |
| `field` | Seulement ce champ, avec toutes ses valeurs |
| `value` | Avec `field`, quand il est marqué `searchable` : ses valeurs qui contiennent ce texte. Un tel champ est alimenté par une source externe dont la liste est longue, et ne montre sinon que ses premières valeurs |

```json
{"project": "PLAT", "type": "story"}
{"project": "PLAT", "field": "customer", "value": "acme"}
```

### `browse_hierarchy`

Donne un portefeuille, un programme ou un projet et ce qui est juste en dessous, chacun avec sa charge planifiée, sa capacité, son avancement, ses tickets ouverts et en retard. Scope `projects:read`.

| Argument | Sens |
| --- | --- |
| `node` | Clé ou id d'un nœud ; sans lui, le haut de la hiérarchie |
| `limit` | Enfants par page, de 1 à 50 (50 par défaut) |
| `offset` | `next_offset` de la page précédente |

```json
{}
{"node": "PORTF-HR"}
```

Un projet confidentiel auquel vous n'avez pas accès compte dans les totaux, et apparaît comme `"confidential": true` avec sa seule charge, sans nom.

### `get_resource_load`

Compare la charge d'une ressource ou d'une équipe à sa capacité. Scope `workload:read`.

| Argument | Sens |
| --- | --- |
| `resource` | Nom (ou partie du nom) ou id d'une ressource, ou `me` pour la vôtre |
| `team` | Nom ou id d'une équipe, à la place de `resource` |
| `from`, `to` | Premier et dernier jours |
| `scale` | `day` (92 jours au plus), `week` (53) ou `month` (24) ; sans lui, par jour jusqu'à 31 jours, puis par semaine, puis par mois au-delà d'un an |
| `include_provisional` | Compter les affectations provisoires (`true` par défaut) |
| `offset` | Pour une équipe, `next_offset` de la page précédente des membres |

```json
{"resource": "Camille Martin", "from": "2027-01-11", "to": "2027-01-24"}
{"team": "Plateforme", "from": "2027-01-01", "to": "2027-03-31", "scale": "week"}
```

Le travail sur des tickets que vous ne pouvez pas voir compte dans la charge, sous `hidden_hours`. Quand plusieurs ressources correspondent à un nom, la réponse les liste avec leurs ids pour que l'assistant choisisse.

### `find_availability`

Trouve qui a du temps libre, le plus disponible d'abord. Scope `workload:read`.

| Argument | Sens |
| --- | --- |
| `from`, `to` | Premier et dernier jours, 92 jours au plus |
| `team` | Seulement les membres de cette équipe |
| `min_hours` | Au moins ce nombre d'heures libres, de 1 à 2000 |
| `min_days` | Ou au moins ce nombre de jours ouvrés entièrement libres, de 1 à 92 |
| `include_provisional` | Les affectations provisoires prennent du temps libre (`true` par défaut) |
| `limit` | Ressources par page, de 1 à 50 (20 par défaut) |
| `offset` | `next_offset` de la page précédente |

```json
{"from": "2027-01-11", "to": "2027-01-15", "team": "Plateforme", "min_days": 3}
```

### `create_ticket`

Crée un ticket dans le premier statut de son workflow. Scope `tickets:write`.

| Argument | Sens |
| --- | --- |
| `project` | Clé du projet |
| `type` | Clé du type (`list_options`) |
| `summary` | Le titre |
| `description` | La description, en texte simple ; une ligne vide entre les paragraphes |
| `priority` | `highest`, `high`, `medium` (par défaut), `low` ou `lowest` |
| `assignee` | Qui le traite : un nom, un e-mail, un identifiant, ou `me` |
| `start`, `due` | Premier jour et échéance |
| `parent` | Clé du ticket sous lequel il se place ; obligatoire pour une sous-tâche |
| `fields` | Valeurs des champs du projet, par clé ; valeurs de liste par libellé, personnes par nom |

```json
{"project": "PLAT", "type": "story", "summary": "Migrer vers OIDC", "assignee": "me", "fields": {"application": "Messagerie", "story_points": 3}}
```

### `update_ticket`

Modifie des champs d'un ticket ; ce qui n'est pas donné reste tel quel, et `null` vide un champ. Scope `tickets:write`.

| Argument | Sens |
| --- | --- |
| `key` | Clé du ticket |
| `version` | La `version` lue par `get_ticket` : si quelqu'un a modifié le ticket depuis, rien n'est écrit |
| `summary`, `description`, `priority` | Comme pour `create_ticket` ; une nouvelle description remplace toute l'ancienne |
| `assignee` | Un nom, un e-mail, un identifiant, `me`, ou `null` pour personne |
| `start`, `due` | Des dates, ou `null` |
| `fields` | Valeurs à changer, par clé |

```json
{"key": "PLAT-142", "version": 3, "due": "2027-02-12", "fields": {"story_points": 5}}
```

### `transition_ticket`

Change le statut d'un ticket en suivant son workflow. Scope `tickets:write`.

| Argument | Sens |
| --- | --- |
| `key` | Clé du ticket |
| `to` | Clé du statut à atteindre |
| `transition` | Ou le nom ou l'identifiant de la transition |
| `fields` | Valeurs demandées par une transition, par clé |
| `version` | Facultatif : ne le changer que si personne ne l'a fait depuis la lecture par `get_ticket` |

```json
{"key": "PLAT-142", "to": "in_review"}
```

Le workflow et votre rôle décident. Une transition que vous ne pouvez pas exécuter, ou dont le ticket ne remplit pas la condition, est refusée avec ce qui manque, et l'assistant reçoit celles que vous pouvez exécuter.

### `add_comment`

Commente un ticket. Scope `tickets:write`.

| Argument | Sens |
| --- | --- |
| `key` | Clé du ticket |
| `text` | Le commentaire, en texte simple ; les clés de tickets deviennent des liens |
| `visibility` | `internal` (par défaut) : votre équipe seulement ; `public` : aussi le demandeur sur un portail de demandes |

```json
{"key": "PLAT-142", "text": "Déployé en préproduction.", "visibility": "internal"}
```

### `log_time`

Saisit du temps passé sur un ticket, pour vous-même. Scope `time:write`.

| Argument | Sens |
| --- | --- |
| `key` | Clé du ticket |
| `date` | Le jour, aujourd'hui au plus tard |
| `duration` | Combien de temps : `1h30`, `1.5` (heures), `90m` ou `1:30` ; au plus 24 h dans votre journée |
| `comment` | Ce qui a été fait |
| `billable` | Facturable à un client (`false` par défaut) |
| `remaining` | Le reste à faire du ticket ensuite ; absent, il baisse du temps saisi |

```json
{"key": "PLAT-142", "date": "2027-01-11", "duration": "1h30", "comment": "Client OIDC configuré"}
```

### `assign_resource`

Affecte une ressource à un ticket sur une ou plusieurs périodes. Scope `workload:write`.

| Argument | Sens |
| --- | --- |
| `key` | Clé du ticket |
| `resource` | Nom (ou une partie), identifiant, ou `me` |
| `segments` | Les périodes, qui ne partagent jamais un jour : chacune avec `start`, `end` et l'un de `hours_per_day`, `percent` (de la capacité) ou `total_hours` (réparties sur ses jours ouvrés) |
| `provisional` | Prévisionnelle, pas ferme (`false` par défaut) |
| `force` | L'écrire même au-delà de la capacité, si votre rôle le permet |

```json
{"key": "PLAT-142", "resource": "Camille Martin", "segments": [{"start": "2027-01-11", "end": "2027-01-15", "hours_per_day": 4}]}
```

L'application vérifie la charge de chaque jour par rapport à la capacité de la ressource, comme sur la page du ticket. En mode bloquant, une surcharge est refusée, et l'assistant reçoit les jours en excès, en heures : il peut proposer d'autres jours, quelqu'un d'autre, ou de forcer si votre rôle le permet. En mode avertissement, l'affectation est écrite et ces jours sont listés.

## Quand quelque chose est refusé

L'assistant reçoit la raison et corrige le plus souvent son appel tout seul. Ce que vous pouvez avoir à faire :

| Code | Ce que cela veut dire |
| --- | --- |
| `insufficient_scope` | Vous n'avez pas accepté ce scope : connectez à nouveau l'assistant |
| `not_found` | Cela n'existe pas, ou vous ne pouvez pas le voir |
| `permission.denied` | Votre rôle ne le permet pas, par exemple une transition réservée aux chefs de projet |
| `validation_failed` | Une valeur manque ou est incorrecte : `errors` nomme les champs |
| `workload.overload` | L'affectation surchargerait la ressource : `days` liste les jours, `forceable` dit si vous pouvez forcer |
| `conflict` | Quelqu'un a modifié le ticket entre-temps : rien n'a été écrit ; l'assistant le relit et vous le dit |
| `too_many_requests` | Trop d'appels : il doit attendre |
| `unavailable` | L'application ne répond pas : réessayez plus tard |
