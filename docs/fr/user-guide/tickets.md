# Tickets

Les tickets portent le travail d’un projet : stories, tâches, bugs, epics et leurs sous-tâches. Cette page traite de la création et de la modification des tickets, de la page d’un ticket, des commentaires, des pièces jointes, des liens, des sous-tâches et des epics, de l’historique, des changements de statut, de la liste **Mes tickets** et de la modification de plusieurs tickets à la fois.

In English: [Tickets](../../en/user-guide/tickets.md)

## Créer un ticket

Vous créez des tickets dans un projet où vous avez **Créer un ticket**. Sélectionnez **Nouveau ticket** :

- dans **Mes tickets**, où vous choisissez d’abord le **Projet** ;
- sur la page d’un projet, ou sur un board, pour ce projet.

Remplissez ensuite la fenêtre :

1. Choisissez le **Type** : les types viennent de la configuration du projet, par exemple Epic, Story, Tâche ou Bug.
2. Saisissez le **Résumé**, la ligne qui nomme le ticket.
3. Si vous le souhaitez, rédigez la **Description**, indiquez la **Priorité** (**Moyenne** par défaut), le **Responsable**, les dates de **Début** et d’**Échéance**, et les **Champs de ce type** qu’ajoute votre configuration. Les champs obligatoires sont signalés.
4. Sélectionnez **Créer**. La page du ticket s’ouvre.

Chaque ticket reçoit une clé formée de la clé de son projet et d’un numéro, comme `SITE-12`. La clé reste valable si le ticket passe ensuite dans un autre projet.

## La page d’un ticket

Ouvrez un ticket depuis une liste, un board ou un lien. Le fil d’Ariane indique son projet et, pour une sous-tâche ou un ticket rattaché à une epic, son parent.

![La page du ticket Concevoir la page d’accueil : son statut et ses actions, sa description, l’affectation de la ressource qui le conçoit, et ses détails à droite](images/issue.png)

- En haut : le type, la clé, le résumé et les actions : le statut, **Modifier**, **Déplacer**, **Changer de parent**, **Ajouter une sous-tâche**, **Saisir du temps** et **Observer**. Vous ne voyez que les actions qui vous sont permises.
- Au centre : la **Description**, l’**Avancement** d’une epic, les affectations de ressources (voir [Ressources et charge](workload.md)), les **Pièces jointes**, les **Sous-tâches et liens**, puis trois onglets : **Activité**, **Commentaires** et le temps passé (voir [Suivi du temps](time-tracking.md)).
- À droite, les **Détails** : **Responsable**, **Rapporteur**, **Priorité**, **Début**, **Échéance**, le temps passé et le reste à faire, les **Versions corrigées** et les champs personnalisés ; puis le projet de rattachement du ticket et sa date de création.

La page se met à jour d’elle-même quand quelqu’un d’autre modifie le ticket. Si vous avez un formulaire ouvert à ce moment-là, votre saisie est conservée et un message vous propose de **Recharger**.

## Modifier un ticket

Avec **Modifier** sur le projet, sélectionnez **Modifier**. Vous pouvez changer le résumé, la description, la priorité, le responsable, les dates et les champs du type du ticket. Sélectionnez **Enregistrer**.

Si quelqu’un a modifié le ticket depuis l’ouverture du formulaire, l’application n’écrase pas son changement : elle vous demande de recharger le ticket, puis de refaire le vôtre.

La description s’écrit dans un éditeur de texte riche : gras, italique, barré, code, titres, listes à puces et numérotées, citations, blocs de code et liens.

## Changer le statut

Le bouton de statut, en haut de la page, affiche le statut actuel. Ouvrez-le pour voir les transitions que le workflow du ticket autorise depuis ce statut, chacune avec le statut auquel elle mène ; la première a aussi son propre bouton. Sélectionnez une transition pour la lancer.

Certaines transitions demandent d’abord des champs, dans une fenêtre. D’autres sont réservées à certains rôles ou groupes, ou renseignent pour vous un champ ou le responsable : c’est la configuration du projet qui en décide (voir [Administration](administration.md)). Sans **Modifier** sur le projet, vous voyez le statut sans le bouton.

## Commentaires

L’onglet **Commentaires** présente les commentaires, du plus ancien au plus récent. Avec **Commenter** sur le projet :

1. Écrivez dans **Ajouter un commentaire**. Tapez `@` pour mentionner quelqu’un : cette personne est notifiée. Tapez `#` pour citer un autre ticket : sa clé devient un lien.
2. Choisissez qui le voit : **Interne** (les membres qui voient le ticket) ou **Public (portail)**, montré aussi au demandeur sur le portail de demandes (voir [Portails de demandes](portals.md)). Les commentaires sont internes par défaut.
3. Sélectionnez **Commenter**.

Vous pouvez modifier ou supprimer vos propres commentaires. Les membres qui administrent le projet peuvent supprimer le commentaire de n’importe qui, sans jamais le modifier. Un commentaire supprimé laisse une trace dans le ticket. Un commentaire écrit par une transition porte la mention **via le workflow**.

## Pièces jointes

La carte **Pièces jointes** contient les fichiers du ticket. Avec **Modifier** sur le projet, déposez des fichiers sur la carte ou sélectionnez **Choisir des fichiers**.

Chaque fichier est analysé par l’antivirus avant de pouvoir être téléchargé. Son état s’affiche pendant l’attente : **En attente**, **Analyse en cours**, puis **Sain**. Un fichier **Infecté** indique le virus détecté et n’est jamais téléchargeable ; un fichier **Refusé** n’est pas arrivé tel qu’annoncé, ou l’antivirus n’a pas pu le lire jusqu’au bout (archives trop imbriquées, ou trop volumineuses une fois décompressées). La taille maximale d’un fichier et le quota de stockage de votre organisation sont fixés par les personnes qui exploitent l’application, 50 Mo par fichier par défaut.

Les fichiers que vous ajoutez sont marqués **Interne**. Pour en montrer un au demandeur sur le portail, rendez-le **Public** avec le bouton à côté de lui ; le même bouton le masque de nouveau. Vous pouvez retirer les fichiers que vous avez ajoutés tant que vous pouvez modifier le projet ; les administrateurs du projet peuvent retirer n’importe lequel. Le ticket garde la trace de chaque fichier retiré dans son activité.

## Sous-tâches, parents et epics

Un ticket peut être rattaché à un autre ticket du même projet, comme le permettent les types de la configuration : par exemple une story sous une epic, une sous-tâche sous une story.

- **Ajouter une sous-tâche** crée un ticket sous celui-ci. Le bouton apparaît quand un type de la configuration peut se placer sous le type du ticket.
- **Changer de parent** place le ticket sous un autre ticket de son projet (**Ticket parent**), ou le remet au premier niveau. Une sous-tâche garde toujours un parent.

La page d’une epic présente son **Avancement** : combien de ses tickets sont terminés, en cours ou à faire. Il compte tous les tickets sous l’epic, sous-tâches exclues, et seulement ceux des projets que vous pouvez voir.

## Liens entre tickets

La carte **Sous-tâches et liens** liste les sous-tâches et les liens du ticket, avec leur statut. Pour ajouter un lien, sélectionnez **Lier un ticket**, choisissez comment **Ce ticket** se rapporte à l’autre, trouvez le **Ticket** par sa clé ou par des mots de son résumé, puis sélectionnez **Lier**. L’autre ticket peut appartenir à un autre projet. Il faut **Modifier** sur les deux projets.

| Relation | Vue de l’autre côté |
| --- | --- |
| **Bloque** | **Bloqué par** |
| **Dépend de** | **Requis par** |
| **Duplique** | **Dupliqué par** |
| **Lié à** | **Lié à** |

**Bloque** et **Dépend de** sont des dépendances : le second ticket commence une fois le premier terminé. Elles portent un décalage en jours ouvrés, que le Gantt utilise (voir [Planification et Gantt](gantt.md)). Modifiez-le avec le bouton chronomètre à côté du lien. Retirez un lien avec le bouton de suppression du lien : il disparaît des deux tickets.

## Versions corrigées

**Versions corrigées** liste les versions du projet dans lesquelles le ticket est livré. Avec **Modifier** sur le projet, sélectionnez le bouton de modification à côté et cochez les versions. Les versions du projet se gèrent depuis sa page (voir [Portefeuilles, programmes et projets](projects.md#gérer-les-versions-dun-projet)).

## Déplacer un ticket vers un autre projet

Sélectionnez **Déplacer**, puis le **Projet cible**. Il faut **Modifier** sur le projet du ticket et **Créer un ticket** sur le projet cible.

Si les deux projets n’utilisent pas la même configuration, associez chaque type et chaque statut absent du projet cible dans **Types et statuts du projet cible**. La fenêtre indique les champs dont les valeurs seront perdues, et les tickets déplacés : le ticket et ses sous-tâches reçoivent de nouvelles clés dans le projet cible, et leurs anciennes clés y mènent toujours. Un ticket rattaché à un parent le quitte, puisque le parent reste dans son projet. Sélectionnez **Déplacer**.

## Observer un ticket

Sélectionnez **Observer** pour suivre un ticket ; le bouton affiche alors **Observé**, avec le nombre d’observateurs. Sélectionnez-le de nouveau pour arrêter.

La configuration du projet décide qui est notifié de quoi. Par défaut, le rapporteur, le responsable et les observateurs sont prévenus d’un nouveau ticket, d’un changement de statut et d’un nouveau commentaire ; le responsable, de son assignation ; les personnes mentionnées, de leur mention. Vous ne recevez jamais de notification pour vos propres changements. La façon de les recevoir, dans l’application ou par e-mail, se règle dans votre compte (voir [Guide utilisateur](README.md)).

## Historique

L’onglet **Activité** raconte l’histoire du ticket, du plus récent au plus ancien : qui l’a créé, a changé quel champ de quelle valeur à quelle valeur, l’a déplacé, lié, a joint ou retiré un fichier, a commenté, a saisi du temps. Les changements faits par l’API, par MCP, par le portail ou par un import l’indiquent. Pour les textes longs comme la description, sélectionnez **Voir avant et après**. **Voir l’activité plus ancienne** charge la suite.

## Mes tickets

**Mes tickets**, dans le menu de navigation, liste les tickets qui vous sont assignés ou que vous avez signalés, les plus récents d’abord, avec leur **Projet**, leur **Statut**, leur **Priorité** et leur date de dernière mise à jour (**Mis à jour**).

![Mes tickets : les tickets des projets du site et de l’application mobile, avec leur type, leur clé, leur résumé, leur projet, leur statut, leur priorité et leur dernière mise à jour](images/tickets.png)

Sélectionnez **Afficher plus** pour charger les suivants. Le bouton **Exporter** enregistre toute la liste dans un fichier CSV ou Excel (voir [Exporter une liste](search.md#exporter-une-liste)). Pour toute autre liste de tickets, passez par la recherche (voir [Recherche et filtres](search.md)).

## Modifier plusieurs tickets à la fois

Depuis les résultats d’une recherche, vous pouvez modifier de nombreux tickets ensemble.

1. Cochez les tickets, ou la case de l’en-tête pour sélectionner ceux qui sont chargés. Quand tous les tickets chargés sont sélectionnés et que la requête en trouve davantage, **Sélectionner les … résultats** étend la sélection à tous.
2. Dans la barre qui apparaît, choisissez :
   - **Modifier** : changer la **Priorité**, le **Responsable**, la **Date de début**, l’**Échéance**, et les champs personnalisés communs à tous les tickets sélectionnés. Pour chacun, choisissez **Conserver**, **Définir** ou **Effacer** : seul ce que vous choisissez change.
   - **Changer le statut** : choisir un statut parmi ceux qu’une transition atteint depuis les tickets sélectionnés, avec le nombre de tickets qu’elle atteint. Chaque ticket lance la transition de son propre workflow, avec ses règles.
   - **Déplacer** : choisir le projet cible et associer types et statuts, comme pour un seul ticket. Les sous-tâches suivent leur parent ; celles sélectionnées sans lui restent où elles sont.
3. Confirmez.

Chaque ticket est vérifié selon ses propres règles. Un ticket que vous ne pouvez pas modifier, dans un projet archivé, ou sans transition vers le statut choisi reste tel quel, et les autres sont modifiés. Le rapport donne le résultat de chaque ticket : **Modifié**, **Déjà ainsi**, **Laissé tel quel** avec la raison, ou **Déplacé avec son parent**, avec les nouvelles clés des tickets déplacés.

Jusqu’à 100 tickets, la modification se fait immédiatement et le rapport s’affiche aussitôt. Au-delà, jusqu’à 10 000 tickets, elle se déroule en arrière-plan : sélectionnez **Suivre** pour voir son avancement, et vous êtes notifié à la fin. Le rapport est conservé 7 jours, pour vous seul.
