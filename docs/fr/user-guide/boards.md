# Boards et sprints

Un board affiche les tickets d’une requête dans des colonnes qui suivent leur workflow. Un board Kanban suit un flux continu ; un board Scrum planifie en plus ses tickets en sprints depuis un backlog, et en suit le burndown et la vélocité. Cette page explique comment créer et configurer un board, déplacer les cartes, planifier et mener les sprints, et lire les rapports.

In English: [Boards and sprints](../../en/user-guide/boards.md)

## Qui peut faire quoi

Un board appartient à un nœud de la hiérarchie : un portefeuille, un programme ou un projet. Qui voit le nœud voit le board, et chaque membre n’y voit que les tickets qu’il a le droit de voir.

| Action | Permission nécessaire sur le nœud du board |
| --- | --- |
| Ouvrir le board, le filtrer, lire le backlog et les rapports | Voir |
| Déplacer une carte vers une autre colonne | Le déplacement lance une transition du workflow : les règles de la transition s’appliquent |
| Créer, configurer ou supprimer un board | **Gérer les boards** |
| Réordonner les cartes, planifier le backlog, créer, démarrer, clôturer et supprimer des sprints | **Gérer les sprints** |

Dans les rôles par défaut, **Chef de projet** et **Administrateur de nœud** ont ces deux permissions ; **Contributeur** et **Lecteur** ne les ont pas. Les admins de l’organisation peuvent tout faire. Voir [Administration](administration.md) pour les rôles, et [Portefeuilles, programmes et projets](projects.md) pour les accès sur un nœud.

Un board d’un nœud archivé est en lecture seule : le sous-titre indique **Archivé : lecture seule**.

## Trouver un board

Choisissez **Boards** dans la navigation. La page liste les boards que vous voyez, regroupés par nœud, chacun avec son filtre. Depuis la page d’un nœud, le bouton **Boards** n’ouvre que les boards de ce nœud ; **Tous les boards** ramène à la liste complète.

## Créer un board

1. Sur la page **Boards**, choisissez **Nouveau board**.
2. Choisissez le **Portefeuille, programme ou projet** auquel il appartient. Seuls les nœuds où vous gérez les boards sont proposés.
3. Choisissez le **Type** : **Kanban** ou **Scrum**. Il ne peut plus être changé ensuite.
4. Donnez-lui un **Nom** et un **Filtre** : une requête du langage de recherche, par exemple `project = SITE`. Laissé vide, le board montre tous les tickets que vous voyez. Le langage est décrit dans [Recherche et filtres](search.md).
5. Choisissez l’**Estimation** : **Points d’histoire** ou **Heures (estimation initiale)**, et les **Couloirs à l’ouverture**.
6. Choisissez **Créer le board**.

Un nouveau board commence avec une colonne par catégorie de statut (À faire, En cours, Terminé) et deux filtres rapides, « Mes tickets » et « Bugs ». Modifiez-les avec **Configurer le board**.

## Configurer un board

Choisissez **Configurer le board** sur le board. Outre le nom, le filtre, l’estimation et les couloirs, vous réglez :

- les **Colonnes** : 12 au plus. Chaque colonne a un nom, un ou plusieurs **Statuts**, et une **Limite WIP** facultative (travail en cours). Un statut va dans une seule colonne ; la liste signale ceux déjà **dans une autre colonne**. Les boutons à côté de chaque colonne la montent, la descendent ou la suppriment ; **Ajouter une colonne** en ajoute une ;
- les **Filtres rapides** : 10 au plus, chacun avec un **Libellé** et une **Requête** (une clause du langage, sans `ORDER BY`), par exemple `assignee = currentUser()`.

Les tickets dont aucune colonne ne prend le statut restent hors du board ; le sous-titre les compte, par exemple « 2 sans colonne ».

Pour supprimer le board, choisissez **Supprimer le board** dans la même fenêtre. Ses tickets restent tels quels.

## Utiliser un board Kanban

![Le Tableau de l’application mobile : colonnes À faire, En cours et Terminé avec leurs cartes, filtres rapides et choix des couloirs au-dessus](images/kanban-board.png)

Chaque carte montre la clé, le titre, le type, la priorité, l’assigné, l’estimation et l’epic du ticket, et **Bloqué par** avec les clés des tickets qui le bloquent. L’en-tête de chaque colonne donne son nombre de tickets, l’estimation totale (les tickets sans estimation comptés à part, par exemple « 2 non estimés ») et sa limite WIP : **Limite atteinte** à la limite, **Limite dépassée** au-delà.

Au-dessus des colonnes :

- **Filtre du board** affiche la requête du board ; **Ouvrir dans la recherche** la lance dans la recherche ;
- **Filtres rapides** : choisissez une puce pour ajouter sa clause au filtre ; plusieurs puces se combinent ;
- **Couloirs** : **Sans couloirs**, **Par assigné** ou **Par epic**. Les cartes sans assigné ou sans epic viennent en dernier.

Un board montre les 1 000 premiers tickets de son filtre. Une cellule affiche 20 cartes ; **Afficher N tickets de plus** montre les autres. Sur le board d’un projet, **Nouveau ticket** crée un ticket dans ce projet.

Les changements des autres membres apparaissent sur le board au fil de l’eau.

### Déplacer une carte

Faites glisser une carte vers une autre colonne. Le déplacement lance la transition du workflow qui mène du statut du ticket à un statut de cette colonne, avec ses conditions et ses validateurs :

- si la transition demande des champs, son formulaire s’ouvre ;
- si plusieurs transitions mènent à la colonne, une fenêtre demande laquelle ;
- si aucune transition ne peut s’exécuter, la carte revient à sa place et un message en donne la raison, par exemple « aucune transition de son workflow ne mène de En cours à À faire ».

Au clavier, placez le focus sur une carte, ouvrez son menu (**Déplacer SITE-12**) et choisissez **Déplacer vers** une colonne.

### Réordonner les cartes

Les cartes suivent l’ordre propre au board, partagé avec son backlog Scrum s’il en a un. Les tickets jamais classés viennent ensuite, dans l’ordre du `ORDER BY` du filtre. Si vous gérez les sprints, faites glisser une carte vers le haut ou le bas de sa colonne, ou utilisez **Monter** et **Descendre** dans son menu.

## Planifier des sprints sur un board Scrum

Un board Scrum a trois vues : **Backlog**, **Sprint actif** et **Rapports**. Il s’ouvre sur le sprint actif s’il y en a un, sinon sur le backlog.

### Le backlog

La vue **Backlog** liste les sprints ouverts, puis le backlog : les tickets du board qui ne sont dans aucun sprint ouvert, hors tickets terminés et sous-tâches. Les sous-tâches suivent leur parent dans un sprint et apparaissent comme un nombre sur sa ligne. Chaque liste affiche son nombre de tickets et son estimation totale.

- **Epics** liste les epics des tickets du backlog avec leur avancement. Choisissez-en une pour n’afficher que ses tickets ; **Afficher tous les tickets** revient à la liste entière.
- Un ticket est dans un seul sprint ouvert au plus, tous boards confondus. Un sprint planifié par un autre board et qui contient des tickets de ce filtre apparaît avec la mention « Planifié par le board *nom*, en lecture seule ici ».
- **Sprints clôturés**, en bas, liste les sprints passés avec ce qu’ils avaient engagé et terminé. **Voir son périmètre** montre chaque ticket, s’il était **Engagé** ou **Ajouté en cours**, et son issue.

### Créer un sprint et le remplir

1. Choisissez **Créer un sprint**. Son **Nom** est facultatif : laissé vide, il prend le nom du projet, par exemple « SITE Sprint 5 ». L’**Objectif** et les **Dates** sont facultatifs à ce stade (les deux dates, ou aucune).
2. Faites glisser des tickets du backlog vers le sprint, ou ouvrez le menu d’un ticket (**Planifier SITE-12**) et choisissez **Déplacer vers** le sprint. Le même menu propose **Renvoyer au backlog**, **Placer en haut**, **Monter**, **Descendre** et **Placer en bas**.

Ajouter un ticket au sprint actif, ou l’en retirer, demande une confirmation : le changement est conservé pour le burndown.

**Modifier le sprint** et **Supprimer le sprint** se trouvent dans le menu d’actions du sprint. Seul un sprint pas encore démarré peut être supprimé ; ses tickets retournent au backlog.

### Démarrer un sprint

Un board a un seul sprint actif à la fois. Choisissez **Démarrer le sprint** sur un sprint planifié, vérifiez son nom et son objectif, et indiquez ses dates de **Début** et de **Fin**, obligatoires. Ses tickets, avec leurs estimations à cet instant, deviennent le périmètre engagé.

### Mener le sprint actif

![Le board Sprints du site sur son sprint actif, Sprint 4, avec ses dates, les jours restants, son objectif et ses colonnes](images/scrum-board.png)

La vue **Sprint actif** montre les tickets du sprint dans les colonnes du board, sous un en-tête avec ses dates, les jours restants et son objectif. Les cartes se déplacent et se réordonnent comme sur un board Kanban, avec les mêmes filtres rapides et couloirs.

### Clôturer un sprint

1. Choisissez **Clôturer le sprint**, dans la vue du sprint actif ou dans le backlog.
2. La fenêtre compte les tickets terminés et non terminés. Sous **Déplacer les tickets non terminés vers**, choisissez **Le backlog**, **Un sprint à venir** du board, ou **Un nouveau sprint**.
3. Choisissez **Clôturer le sprint**.

Le sprint conserve le périmètre engagé et terminé, pour la vélocité.

## Estimation

Chaque board estime dans une seule unité, choisie dans sa configuration :

- **Points d’histoire** : le champ **Points** du ticket ;
- **Heures (estimation initiale)** : le champ **Estimation initiale** du ticket, en heures. Le burndown d’un board en heures s’appuie, lui, sur le champ **Reste à faire** (voir [Suivi du temps](time-tracking.md)).

Les colonnes, les sprints et le backlog affichent leur total, les tickets sans estimation comptés à part. La charge reste toujours en heures, via les affectations : voir [Ressources et charge](workload.md#affectations).

## Rapports

La vue **Rapports** d’un board Scrum présente deux rapports, chacun lisible en **Graphique** ou en **Tableau**.

**Burndown** : ce qui reste à faire à la fin de chaque jour d’un sprint, face à la courbe **Idéal**. Choisissez le **Sprint** : l’actif, ou un sprint clôturé. Le reste est l’estimation des tickets du sprint non terminés (points d’histoire, ou reste à faire sur un board en heures). Les tickets ajoutés ou retirés, les estimations modifiées et les tickets rouverts apparaissent le jour où ils arrivent. La courbe idéale ne descend que les jours ouvrés du calendrier de l’organisation. Une phrase sous le graphique situe le dernier jour connu par rapport à la courbe idéale.

**Vélocité** : ce que les derniers sprints clôturés ont **Engagés** et **Terminés**, et leur **Moyenne**. Choisissez le nombre de sprints affichés (3, 6, 9 ou 12 ; 6 par défaut). Un sprint garde l’unité avec laquelle il a démarré : si l’estimation du board a changé depuis, ce sprint affiche **Estimé en** son unité et reste hors du graphique et de la moyenne.

Un burndown peut aussi être placé sur un tableau de bord : voir [Tableaux de bord](dashboards.md).

## Voir aussi

- `sprint IN openSprints()` trouve dans la recherche les tickets des sprints ouverts : voir [Recherche et filtres](search.md).
- Les versions et livraisons d’un projet : voir [Portefeuilles, programmes et projets](projects.md).
