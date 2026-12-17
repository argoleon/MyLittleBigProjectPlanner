# Utiliser un assistant IA (MCP)

My Little Big Project Planner a un serveur MCP : un assistant IA (Claude, ChatGPT, l'assistant d'un IDE…) peut chercher des tickets, lire l'état d'un portefeuille ou trouver qui est disponible, en votre nom. Cette page explique comment en connecter un et ce que font ses outils. Spécification §16. La construction du serveur est décrite dans le [guide du développeur](../en/developer-guide/mcp.md) (en anglais).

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
- Il n'a que les **scopes** que vous acceptez : `tickets:read`, `projects:read` et `workload:read` pour les outils ci-dessous.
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

Tous ne font que lire. Les réponses sont courtes : une longue liste arrive par pages, et un long texte est coupé par `…`. L'assistant demande la suite quand il en a besoin.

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

```json
{"project": "PLAT", "type": "story"}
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

## Quand quelque chose est refusé

L'assistant reçoit la raison et corrige le plus souvent son appel tout seul. Ce que vous pouvez avoir à faire :

| Code | Ce que cela veut dire |
| --- | --- |
| `insufficient_scope` | Vous n'avez pas accepté ce scope : connectez à nouveau l'assistant |
| `not_found` | Cela n'existe pas, ou vous ne pouvez pas le voir |
| `too_many_requests` | Trop d'appels : il doit attendre |
| `unavailable` | L'application ne répond pas : réessayez plus tard |
