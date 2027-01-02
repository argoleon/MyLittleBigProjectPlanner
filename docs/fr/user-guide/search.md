# Recherche et filtres

La page **Recherche** retrouve des tickets dans tous les projets que vous pouvez voir, avec un constructeur visuel ou un langage de requête. Ce même langage alimente les boards, le Gantt, les tableaux de bord, l’API et le serveur MCP. Cette page décrit la recherche, le langage de requête complet, les filtres enregistrés et leur partage, et l’export d’une liste de tickets.

In English: [Search and filters](../../en/user-guide/search.md)

## Rechercher des tickets

Ouvrez **Recherche** dans le menu de navigation. La page offre deux façons d’écrire une recherche, au choix avec **Constructeur** et **Requête** au-dessus des résultats ; l’application retient votre choix. Les résultats ne comprennent jamais que les tickets des projets que vous pouvez voir.

![La page de recherche sur les tickets du projet du site : les filtres enregistrés à gauche, les critères du constructeur, et les tickets dans un tableau](images/search.png)

Le nombre de résultats s’affiche sous le titre. L’adresse de la page contient la requête : ajoutez-la à vos favoris ou envoyez-la à un collègue, qui verra les résultats que ses propres droits permettent.

### Avec le constructeur

Le constructeur propose une rangée de critères, combinés par AND : **Projet**, **Type**, **Statut**, **Responsable** (**Moi**, ou des personnes recherchées par leur nom), **Priorité**, **Échéance** (**En retard**, **Cette semaine**, **Ce mois-ci**, **Sans échéance**, ou une **Période personnalisée…**), **Créé le** (**7 derniers jours**, **30 derniers jours**, ou une période personnalisée) et **Texte contenu**. Les résultats suivent chaque changement.

Le constructeur écrit une requête ; passez en mode **Requête** pour la voir et l’affiner. Une requête que le constructeur ne sait pas afficher, par exemple avec un OR, reste dans l’éditeur.

### Avec une requête

En mode **Requête**, tapez la requête et appuyez sur Entrée, ou sélectionnez **Rechercher**. Maj+Entrée passe à la ligne.

Des suggestions suivent votre curseur : champs, opérateurs, fonctions et valeurs comme les statuts, les types, les projets et les personnes, chacune avec son libellé dans votre langue. Parcourez-les avec les flèches, acceptez-en une avec Entrée, fermez-les avec Échap ; Ctrl+Espace les ouvre.

Les requêtes utilisent des identifiants stables, les mêmes dans toutes les langues : `status = in_progress`, jamais le libellé traduit du statut.

## Le langage de requête

Une requête est une suite de conditions, suivie d’un tri facultatif :

```
project = SITE AND statusCategory != done ORDER BY due ASC
```

- Une condition nomme un champ, un opérateur et une valeur : `priority = high`.
- Les conditions se combinent avec `AND`, `OR` et `NOT`, et se regroupent entre parenthèses. `NOT` passe en premier, puis `AND`, puis `OR` : `type = bug OR type = task AND priority = high` se lit `type = bug OR (type = task AND priority = high)`.
- Les mots-clés (`AND`, `OR`, `NOT`, `IN`, `IS`, `EMPTY`, `NULL`, `ORDER BY`, `ASC`, `DESC`) et les noms de champ s’écrivent en majuscules ou en minuscules, indifféremment.
- Une requête vide trouve tous les tickets que vous pouvez voir.
- Une condition sur un champ vide est fausse : `assignee != currentUser()` écarte les tickets sans responsable, alors que `NOT assignee = currentUser()` les garde.

### Opérateurs

| Opérateur | Signification | Exemple |
| --- | --- | --- |
| `=` `!=` | Égal, différent | `status = in_progress` |
| `<` `<=` `>` `>=` | Avant, après, moins, plus | `created > -7d`, `priority >= high` |
| `IN (…)` `NOT IN (…)` | L’une des valeurs, aucune d’elles | `status IN (todo, in_progress)` |
| `~` `!~` | Contient les mots, ne les contient pas | `text ~ "page accueil"` |
| `IS EMPTY` `IS NOT EMPTY` | N’a pas de valeur, en a une (`NULL` vaut `EMPTY`) | `assignee IS EMPTY` |
| `WAS` `WAS IN (…)` | A la valeur maintenant, ou l’a eue avant | `status WAS in_review` |
| `CHANGED` | A changé au moins une fois (voir [Rechercher dans l’historique](#rechercher-dans-lhistorique)) | `status CHANGED AFTER -7d` |

### Champs

| Champ | Opérateurs | Valeurs |
| --- | --- | --- |
| `key` | `=` `!=` `IN` | Clés de ticket : `SITE-12` |
| `project` | `=` `!=` `IN` | Clés de projet, ou `descendantsOf(…)` après `IN` |
| `type` | `=` `!=` `IN` | Clés de type : `epic`, `story`, `task`, `bug`, `subtask`… |
| `status` | `=` `!=` `IN` | Clés de statut : `todo`, `in_progress`, `in_review`, `done`, `cancelled`… |
| `statusCategory` | `=` `!=` `IN` | `todo`, `in_progress`, `done`, quel que soit le workflow |
| `priority` | toutes les comparaisons, `IN` | `highest`, `high`, `medium`, `low`, `lowest` |
| `assignee`, `reporter` | `=` `!=` `IN` `IS EMPTY` | Adresses e-mail, ou `currentUser()` |
| `parent` | `=` `!=` `IN` `IS EMPTY` | Clés de ticket |
| `summary` | `~` `!~` | Des mots |
| `description` | `~` `!~` `IS EMPTY` | Des mots |
| `text` | `~` `!~` | Des mots, dans le résumé, la description et les commentaires |
| `created`, `updated` | toutes les comparaisons | Dates et durées |
| `due`, `start` | toutes les comparaisons, `IS EMPTY` | Dates et durées |
| `sprint` | `=` `!=` `IN` `IS EMPTY` | Noms de sprint, ou `openSprints()` après `IN` |
| `fixVersion` | `=` `!=` `IN` `IS EMPTY` | Noms de version : `"2.1"` |
| `late` | `=` `!=` | `true` ou `false` : occurrences récurrentes dont le jour est passé sans qu’elles soient terminées |

`IN` s’accompagne de `NOT IN` partout où il est permis. Les clés des types et des statuts sont celles de vos configurations de projet ; les suggestions les proposent.

Les champs personnalisés se désignent par leur clé, comme `story_points`, et acceptent les opérateurs qui conviennent à leur nature : `story_points > 3`, `story_points IS EMPTY`. Les valeurs de liste s’écrivent avec l’un de leurs libellés.

### Valeurs

- Une valeur est un mot (`in_progress`, `SITE-12`, `ines.moreau@example.org`) ou un texte entre guillemets (`"Refonte du site"`, `'2.1'`). Mettez entre guillemets une valeur qui contient des espaces ou d’autres caractères que des lettres, des chiffres et `_ - . @ : /`. Entre guillemets, `\` neutralise le caractère suivant.
- Les dates s’écrivent `2026-11-20`, ou `"2026-11-20 09:30"` entre guillemets avec une heure, dans votre fuseau horaire.
- Les durées partent de maintenant : `-7d` signifie il y a 7 jours, `2w` dans 2 semaines. Les unités sont `y` (années), `M` (mois), `w` (semaines), `d` (jours), `h` (heures) et `m` (minutes).

### Fonctions

| Fonction | Représente | Exemple |
| --- | --- | --- |
| `currentUser()` | Vous, la personne qui lance la requête | `assignee = currentUser()` |
| `now()` | L’instant présent | `due < now()` |
| `startOfDay()`, `endOfDay()` | Début ou fin de la journée | `updated > startOfDay()` |
| `startOfWeek()`, `endOfWeek()` | Lundi ou dimanche de cette semaine | `due <= endOfWeek()` |
| `startOfMonth()`, `endOfMonth()` | Ce mois-ci | `created >= startOfMonth()` |
| `startOfYear()`, `endOfYear()` | Cette année | `due <= endOfYear()` |
| `descendantsOf("CLÉ")` | Un nœud et tous les projets en dessous | `project IN descendantsOf("NUM")` |
| `openSprints()` | Les sprints en cours | `sprint IN openSprints()` |

Jours, semaines, mois et années suivent votre fuseau horaire. `descendantsOf` prend la clé d’un portefeuille, d’un programme ou d’un projet (voir [Portefeuilles, programmes et projets](projects.md)).

### Rechercher dans l’historique

`WAS` et `CHANGED` lisent l’historique des tickets.

- `status WAS in_review` trouve les tickets en revue, et ceux qui l’ont été un jour, même s’ils l’ont quittée depuis. `status WAS IN (in_review, done)` accepte plusieurs valeurs. Pour les tickets qui n’ont jamais été en revue, écrivez `NOT status WAS in_review`.
- `status CHANGED` trouve les tickets dont le statut a changé au moins une fois. Ajoutez une ou plusieurs précisions, dans n’importe quel ordre, chacune une fois : la requête trouve alors les tickets dont **un même** changement les respecte toutes.

| Précision | Garde les changements | Exemple |
| --- | --- | --- |
| `FROM` | Qui ont remplacé cette valeur, ou l’une d’une liste | `status CHANGED FROM in_review` |
| `TO` | Qui ont mis cette valeur, ou l’une d’une liste | `priority CHANGED TO (high, highest)` |
| `BY` | Faits par cette personne | `assignee CHANGED BY currentUser()` |
| `BEFORE`, `AFTER` | Faits avant ou après une date | `status CHANGED TO done AFTER startOfWeek()` |
| `DURING (…, …)` | Faits entre deux dates, dernier jour compris | `status CHANGED DURING (2026-11-01, 2026-11-30)` |

L’historique se recherche pour `type`, `status`, `priority`, `assignee`, `reporter`, `parent`, `due`, `start`, `fixVersion` et les champs personnalisés. Pour `summary`, `description` et les champs de texte mis en forme, seul `CHANGED` est disponible, sans `FROM` ni `TO`. Les autres champs, et les champs calculés, n’ont pas d’historique : la page le signale.

### Rechercher par les liens

Deux fonctions sont des conditions à elles seules, sans champ ni opérateur :

- `linkedTo("SITE-12")` trouve les tickets liés à SITE-12. Ajoutez un type de lien pour ne garder que ceux-là : `linkedTo("SITE-12", blocks)` trouve les tickets qui bloquent SITE-12.
- `hasLink()` trouve les tickets qui ont au moins un lien, `hasLink(blocked_by)` ceux qu’un autre ticket bloque.

Les types sont `blocks` (bloque), `blocked_by` (bloqué par), `depends_on` (dépend de), `required_by` (requis par), `duplicates` (duplique), `duplicated_by` (dupliqué par) et `relates_to` (lié à) ; ils se lisent depuis les tickets trouvés. Un ticket déplacé dans un autre projet se trouve aussi par son ancienne clé. Les liens vers des tickets que vous ne pouvez pas voir sont écartés, comme s’ils n’existaient pas.

Le critère **Lien** du constructeur écrit ces conditions pour vous.

### Trier les résultats

Terminez la requête par `ORDER BY`, puis un à cinq champs, chacun `ASC` (croissant, par défaut) ou `DESC` : `ORDER BY priority DESC, due ASC`. Les tickets sans valeur viennent en dernier.

Vous pouvez trier par `key`, `project`, `type`, `status`, `statusCategory`, `priority` (`DESC` place la plus haute en premier), `assignee`, `reporter`, `summary`, `created`, `updated`, `due`, `start`, `parent`, et par les champs personnalisés. Sans `ORDER BY`, les tickets les plus récents viennent d’abord ; une recherche de texte présente d’abord les meilleures correspondances.

### Rechercher du texte

`text ~ "page accueil"` trouve les tickets dont le résumé, la description ou l’un des commentaires contient tous les mots donnés, dans n’importe quel ordre. `summary ~` et `description ~` ne cherchent que là.

- Le français et l’anglais sont compris tous les deux : `pages` trouve aussi `page`, et les accents ne comptent pas.
- Un mot de 4 lettres ou plus que personne n’a jamais écrit dans votre organisation est traité comme une faute de frappe possible : il trouve aussi les mots proches déjà écrits, comme `navigaton` pour `navigation`.

### Exemples

| Pour trouver | Requête |
| --- | --- |
| Vos tickets ouverts | `assignee = currentUser() AND statusCategory != done` |
| Les tickets du site par échéance | `project = SITE ORDER BY due` |
| Tout ce qui est urgent dans le portefeuille Services numériques | `project IN descendantsOf("NUM") AND priority >= high` |
| Les tickets sans responsable du sprint en cours | `sprint IN openSprints() AND assignee IS EMPTY` |
| Les bugs signalés cette semaine | `type = bug AND created >= startOfWeek()` |
| Les tickets ouverts à échéance avant la fin de la semaine | `due <= endOfWeek() AND statusCategory != done` |
| Les tickets de la version 2.1 pas encore terminés | `fixVersion = "2.1" AND statusCategory != done` |
| Les tickets que vous avez terminés ces 7 derniers jours | `status CHANGED TO done AFTER -7d BY currentUser()` |
| Les tickets renvoyés après la revue | `status CHANGED FROM in_review TO in_progress` |
| Les tickets ouverts bloqués par un autre | `hasLink(blocked_by) AND statusCategory != done` |
| Les tickets qui parlent de paiement | `text ~ paiement ORDER BY updated DESC` |

### Quand une requête est refusée

Si une requête ne peut pas s’exécuter, la page en donne la raison et surligne la partie concernée : champ ou fonction inconnus, opérateur que le champ n’accepte pas, valeur refusée, guillemet jamais fermé, date écrite autrement que `AAAA-MM-JJ`. Corrigez-la et relancez la recherche. Une requête est limitée à 10 000 caractères, 200 conditions, 500 valeurs dans une liste et 5 champs de tri.

## Choisir les colonnes et le tri

Le tableau des résultats affiche par défaut **Clé**, **Résumé**, **Type**, **Statut**, **Responsable**, **Priorité** et **Échéance**. Le bouton **Colonnes** ajoute **Rapporteur**, **Début**, **Projet**, **Créé le** ou **Modifié le**, ou en masque ; la clé reste toujours. Votre choix est conservé sur cet appareil.

Cliquez sur l’en-tête d’une colonne pour trier selon elle : le `ORDER BY` de la requête change en conséquence. Un ticket marqué **En retard** est une occurrence récurrente dont le jour est passé (voir [Tâches récurrentes](recurring-tasks.md)).

Pour modifier ensemble les tickets sélectionnés, cochez-les : voir [Modifier plusieurs tickets à la fois](tickets.md#modifier-plusieurs-tickets-à-la-fois).

## Filtres enregistrés

Un filtre enregistré garde une requête sous un nom et une icône, pour la relancer en un clic. Le panneau **Filtres enregistrés**, à gauche, présente **Mes filtres** et les filtres **Partagés** avec vous. Cliquez sur l’un d’eux pour le lancer ; la ligne sous le titre nomme alors le filtre, indique s’il est personnel ou partagé, et signale **requête modifiée** dès que vous la changez.

### Enregistrer un filtre

1. Lancez la requête à garder, puis sélectionnez **Enregistrer le filtre**.
2. Saisissez un **Nom** et choisissez une **Icône**. La **Requête enregistrée** montre ce qui est conservé.
3. Dans **Partagé avec**, choisissez **Moi seulement**, **Des groupes** (puis un ou plusieurs groupes) ou **Toute l’organisation**.
4. Sélectionnez **Enregistrer**.

Tout membre peut enregistrer des filtres et les partager. Les personnes avec qui vous partagez un filtre le lancent avec leurs propres droits : chacune ne voit que les tickets qu’elle peut voir.

### Modifier ou supprimer un filtre

Seul le propriétaire d’un filtre le modifie. Ouvrez les actions du filtre dans le panneau, puis :

- **Modifier** ouvre la même fenêtre, avec la requête en cours si le filtre est ouvert : changez le nom, l’icône, la requête ou le partage, et sélectionnez **Enregistrer**, ou **Enregistrer comme nouveau filtre** pour garder l’original.
- **Supprimer** l’efface. Un filtre partagé disparaît pour toutes les personnes avec qui il est partagé. Les administrateurs de l’organisation peuvent aussi supprimer un filtre partagé par quelqu’un d’autre, par exemple celui d’une personne partie.

## Exporter une liste

Le bouton **Exporter** de la page de recherche, et de **Mes tickets**, enregistre la liste dans un **Fichier CSV (.csv)** ou un **Fichier Excel (.xlsx)**. Le fichier contient tous les tickets de la requête, tels que vous les voyez, avec les colonnes affichées, dans leur ordre, et des en-têtes dans votre langue.

- Les fichiers CSV sont en UTF-8, avec des dates ISO, pour que les tableurs de toutes les langues les lisent. Les fichiers Excel ont des cellules typées : nombres, dates et heures se trient et se calculent. Un texte qui commence comme une formule n’est jamais exécuté comme tel.
- Jusqu’à 1 000 tickets, le fichier se télécharge aussitôt. Au-delà, il est préparé en arrière-plan : sélectionnez **Le suivre** pour voir où il en est, et vous êtes notifié quand il est prêt à **Télécharger**.
- Un export contient au plus 100 000 tickets : au-delà, affinez la requête.
- Le fichier est conservé 24 heures, et vous seul pouvez le télécharger.
