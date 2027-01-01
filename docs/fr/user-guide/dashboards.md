# Tableaux de bord

Un tableau de bord rassemble sur une page les gadgets qu’il vous faut voir d’un coup d’œil : vos tickets, les résultats d’une requête, des compteurs, des graphiques, le burndown d’un sprint ou la charge d’une équipe. Cette page explique comment créer un tableau de bord, y ajouter et disposer des gadgets, les paramétrer et partager le tableau de bord.

In English: [Dashboards](../../en/user-guide/dashboards.md)

![Le tableau de bord Lancement du site : ses deux compteurs, Tickets ouverts et Bugs ouverts, et un graphique en anneau des tickets par statut](images/dashboard.png)

## Ouvrir vos tableaux de bord

Choisissez **Tableaux de bord** dans la navigation. La page ouvre le dernier tableau de bord que vous avez consulté, ou le premier si vous n’en avez encore consulté aucun. Le sélecteur **Tableau de bord**, en haut, passe de l’un à l’autre : il liste d’abord **Mes tableaux de bord**, puis ceux **Partagés avec moi**.

Sous le titre, une ligne indique à qui appartient le tableau de bord quand ce n’est pas le vôtre, si vous ne pouvez que le lire, et avec qui il est partagé.

## Choisir son accueil

L’**Accueil**, première page après la connexion, affiche un de vos tableaux de bord ou un tableau partagé avec vous. Ce choix n’engage que vous, dans chaque organisation.

- Si rien n’est encore choisi, sélectionnez **Créer mon accueil** : vous obtenez un tableau de bord qui liste vos tickets, auquel vous pouvez ajouter des gadgets.
- Pour afficher un autre tableau de bord, choisissez-le dans **Tableau de bord affiché** sur l’**Accueil**, ou ouvrez-le et choisissez **En faire mon accueil** dans son menu d’actions. **Aucun** vide la page.

L’accueil se consulte en lecture seule : **Ouvrir le tableau de bord** vous mène là où il se modifie. Si le tableau de bord est supprimé ou n’est plus partagé avec vous, l’accueil propose d’en choisir un autre.

## Créer un tableau de bord

1. Ouvrez le menu des actions du tableau de bord (le bouton à trois points, **Actions du tableau de bord**) et choisissez **Nouveau tableau de bord**. Tant que vous n’en avez aucun, la page propose le même bouton.
2. Saisissez un **Nom** (100 caractères au plus) et choisissez **Créer**.

Le même menu propose **Renommer** et **Supprimer**. Supprimer un tableau de bord supprime ses gadgets, définitivement.

Vous pouvez posséder jusqu’à 50 tableaux de bord, de 30 gadgets chacun au plus.

## Ajouter un gadget

1. Choisissez **Ajouter un gadget**.
2. Choisissez un type dans le catalogue.
3. Pour tous les types sauf **Mes tickets**, les paramètres s’ouvrent : remplissez-les et choisissez **Enregistrer**.

Le gadget s’ajoute à la fin du tableau de bord. Pour modifier ses paramètres plus tard, ouvrez son menu (le bouton à côté de son titre) et choisissez **Paramètres**. Tout type paramétrable accepte aussi un **Titre** facultatif ; vide, le gadget affiche le nom de son type.

## Types de gadgets

| Gadget | Ce qu’il affiche | Paramètres |
| --- | --- | --- |
| **Mes tickets** | Les tickets non résolus qui vous sont assignés, les plus urgents d’abord, avec un lien pour tout voir dans la recherche | Aucun |
| **Résultats de filtre** | Les tickets d’une requête ou d’un filtre enregistré, en tableau, page par page | **Tickets** (requête ou filtre enregistré), **Colonnes** (8 au plus), **Lignes par page** (5, 10 ou 20) |
| **Compteur** | Combien de tickets trouve une requête ou un filtre enregistré ; choisir le nombre les ouvre dans la recherche | **Tickets** |
| **Graphique** | Les tickets comptés par valeur d’un champ, en barres ou en anneau | **Tickets**, **Type de graphique**, **Compter par**, **Valeurs affichées** |
| **Burndown du sprint** | Le burndown du sprint actif d’un board Scrum, en points ou en heures selon le board | **Board Scrum** |
| **Charge de l'équipe** | Le taux d’occupation d’une équipe par ressource et par semaine, à partir de cette semaine, surcharges en évidence | **Équipe**, **Semaines affichées** (de 2 à 12, 4 par défaut) |

### D’où viennent les tickets

**Résultats de filtre**, **Compteur** et **Graphique** prennent leurs tickets :

- soit dans une **Requête** qui leur est propre, écrite dans le langage de requête (par exemple `project = SITE AND statusCategory != done`) ; voir [Recherche et filtres](search.md) ;
- soit dans un **Filtre enregistré**, que le gadget suit : quand le filtre change, le gadget change avec lui.

Si le filtre enregistré est supprimé ou n’est plus partagé avec vous, le gadget le signale : choisissez une autre source dans ses paramètres.

Chacun ne voit que les tickets qu’il a le droit de voir. Un gadget partagé avec un collègue peut donc compter moins de tickets pour lui que pour vous.

### Paramètres d’un graphique

- **Type de graphique** : **Barres** ou **Anneau**.
- **Compter par** : un champ comme le statut, le type, la priorité, l’assigné, le projet, le sprint ou un champ personnalisé. Pour un champ date, choisissez la période avec **Par** (**Jour**, **Semaine** ou **Mois**) ; pour un champ nombre, la **Largeur des tranches**.
- **Valeurs affichées** : de 5 à 20 ; les autres valeurs sont regroupées sous « Autres ».

**Afficher en tableau** présente les chiffres du graphique sous forme de tableau, pour les lire précisément ou avec un lecteur d’écran.

### Burndown du sprint et charge de l’équipe

Le **Burndown du sprint** suit le sprint actif du board choisi ; entre deux sprints, il indique qu’il n’y a pas de sprint actif. **Détail** ouvre les rapports du board (voir [Boards et sprints](boards.md)).

Le gadget **Charge de l'équipe** est une version réduite de la heatmap de charge : **Heatmap complète** ouvre la heatmap filtrée sur l’équipe (voir [Ressources et charge](workload.md)).

Larges d’une colonne ou hauts d’une ligne, ces deux gadgets n’affichent que leur chiffre clé : le travail restant, ou l’occupation moyenne de l’équipe cette semaine et ses surcharges. Tous deux proposent **Afficher en tableau**.

### Quand les tickets changent

Les gadgets se mettent à jour d’eux-mêmes : quand des tickets changent, ils les relisent une fois la rafale de modifications terminée, sans recharger la page. Le gadget **Charge de l'équipe** suit aussi les absences, les capacités et les calendriers.

## Disposer les gadgets

Les gadgets s’enchaînent, dans l’ordre, sur une grille de quatre colonnes. Chacun fait de 1 à 4 colonnes de large et de 1 à 3 lignes de haut.

- Faites glisser un gadget par sa poignée pour le déplacer.
- Ou ouvrez son menu : **Déplacer avant** et **Déplacer après** changent sa place, **Plus large**, **Plus étroit**, **Plus haut** et **Moins haut** sa taille, **Retirer** l’enlève du tableau de bord.

Le menu s’utilise au clavier, et chaque déplacement ou redimensionnement est annoncé aux lecteurs d’écran.

La disposition s’enregistre au fur et à mesure. Si le tableau de bord a été modifié ailleurs entre-temps (dans un autre onglet, ou par un éditeur), votre modification n’est pas enregistrée : la page le signale, et **Recharger** affiche l’état actuel.

## Partager un tableau de bord

Un tableau de bord est d’abord privé : il n’est visible que par vous.

1. Choisissez **Partager**.
2. Dans **Partager avec**, cherchez un membre, un groupe, une équipe, ou toute l’organisation.
3. Choisissez le **Rôle** : **Lecture** ou **Modification**.
4. Choisissez **Partager**.

La fenêtre liste, sous **Partagé avec**, les partages en cours : vous pouvez y changer un rôle ou cesser un partage.

| Rôle | Peut |
| --- | --- |
| Propriétaire | Tout, y compris supprimer le tableau de bord |
| **Modification** | Ajouter, paramétrer, déplacer et retirer des gadgets, renommer le tableau de bord et le partager |
| **Lecture** | Lire le tableau de bord ; aucune commande de modification n’apparaît |

Quand plusieurs partages atteignent une même personne (par exemple en tant que membre et via une équipe), le rôle le plus fort l’emporte. Seul le propriétaire supprime un tableau de bord ; un admin de l’organisation peut aussi supprimer un tableau de bord partagé, par exemple quand son propriétaire est parti.

Quand un tableau de bord n’est plus partagé avec vous, il indique qu’il n’est plus disponible, et **Ouvrir mes tableaux de bord** vous ramène aux vôtres.
