# Planification et Gantt

Les tickets se planifient avec une date de début et une échéance, se relient par des dépendances, et s’affichent sur un diagramme de Gantt à l’échelle d’un projet, d’un programme ou d’un portefeuille entier. Cette page présente les dates d’un ticket, les jalons, les dépendances et leur décalage, l’usage du Gantt à la souris ou au clavier, et l’effet des calendriers sur la planification.

In English: [Planning and Gantt](../../en/user-guide/gantt.md)

## Les dates d’un ticket

Un ticket a un **Début** et une **Échéance** facultatifs, saisis à sa création ou à sa modification (voir [Tickets](tickets.md)). L’échéance ne peut pas précéder le début.

Les dates de planification sont des jours du calendrier, pas des instants : une tâche prévue le lundi reste le lundi pour tous les lecteurs, quel que soit leur fuseau horaire.

## Les jalons

Un jalon est un ticket d’un type jalon, comme le type **Jalon** fourni par défaut. Il tient sur un jour : son début et son échéance, quand les deux sont renseignés, tombent le même jour. Le Gantt l’affiche sous forme de losange. Les types jalons se définissent dans la configuration du projet (voir [Administration](administration.md)).

## Les dépendances

Une dépendance indique qu’un ticket ne peut commencer qu’une fois un autre terminé (fin à début). Deux types de liens font des dépendances :

| Lien sur le ticket | Sens sur le Gantt |
| --- | --- |
| A **Bloque** B (B est **Bloqué par** A) | A est le prédécesseur, B l’attend |
| A **Dépend de** B (B est **Requis par** A) | B est le prédécesseur, A l’attend |

Les dépendances peuvent relier des projets différents.

### Le décalage

Une dépendance porte un décalage en jours ouvrés du calendrier de l’organisation. Avec un décalage de 0, le successeur peut commencer le premier jour ouvré après la fin du prédécesseur. Un décalage de +2 attend deux jours ouvrés de plus ; un décalage négatif fait se chevaucher les tickets (−1 permet au successeur de commencer le dernier jour ouvré du prédécesseur). Le décalage va de −365 à +365.

Sur la page d’un ticket, sous **Sous-tâches et liens**, une dépendance affiche son décalage (« Décalage : 2 jours ouvrés ») ; le bouton à côté le modifie.

### Les dépendances non respectées

La planification est manuelle : rien ne bouge tout seul. Quand un successeur commence avant le premier jour que permet sa dépendance, celle-ci n’est pas respectée. Le Gantt met en évidence la dépendance et son successeur, et la liste au-dessus du diagramme, par exemple « 1 dépendance non respectée », avec le jour au plus tôt où le ticket pourrait commencer. Déplacez l’un des deux tickets, ou modifiez le décalage, pour la résoudre.

Une dépendance qui fermerait un cycle est refusée.

## Ouvrir le Gantt

Le Gantt s’ouvre de deux façons :

- depuis la page d’un nœud, choisissez **Gantt du projet**, **Gantt du programme** ou **Gantt du portefeuille**. Le Gantt s’ouvre sur la requête de ce nœud, par exemple `project = "SITE" ORDER BY start`, ou `project IN descendantsOf("XPC") ORDER BY start` pour un programme ;
- choisissez **Gantt** dans la navigation, saisissez une requête dans **Tickets à planifier** et choisissez **Afficher**. Sans requête, il reprend la dernière lancée dans ce navigateur.

Toute requête du langage de recherche convient (voir [Recherche et filtres](search.md)). Le Gantt montre les tickets des projets que vous voyez, 5 000 au plus ; au-delà, un message invite à affiner la requête.

![Le Gantt du projet Refonte du site : tickets regroupés sous le projet, barres sur plusieurs semaines, flèches de dépendance entre elles](images/gantt.png)

## Lire le Gantt

- À gauche, une liste avec la **Clé**, le **Titre**, le **Début**, la **Fin** et le responsable (**Resp.**) de chaque ticket. À droite, la frise chronologique. Les deux défilent ensemble.
- Les tickets sont regroupés par projet, sous une barre de synthèse qui va du premier début au dernier jour de ses tickets et montre la part de ses tickets terminés. Un projet atteint deux fois par la requête (par deux programmes, par exemple) n’apparaît qu’une fois.
- Une barre couvre les dates du ticket et montre son avancement : la part de ses enfants terminés s’il en a (une epic, une story avec des sous-tâches), sinon 0 % à faire, 50 % en cours, 100 % terminé. Un ticket qui n’a qu’une date dure ce jour-là ; un ticket sans dates a une ligne, mais pas de barre.
- Des flèches relient les prédécesseurs à leurs successeurs.

Au-dessus du diagramme :

- **Échelle** : **Jour**, **Semaine** (par défaut), **Mois** ou **Trimestre** ;
- **Aujourd’hui** fait défiler la frise jusqu’au jour présent ;
- **Affichage** : **Diagramme** ou **Tableau** (voir [La vue tableau](#la-vue-tableau)).

La requête, l’échelle et l’affichage sont conservés dans l’adresse de la page : un Gantt peut être mis en favori ou partagé. Les changements des autres membres mettent le diagramme à jour sur place, et un message le signale.

## Replanifier à la souris

Vous pouvez modifier les tickets des projets où vous avez la permission **Modifier** et qui ne sont pas archivés.

- **Déplacer** une barre : faites-la glisser. Les deux dates bougent du même nombre de jours ; le ticket garde sa durée.
- **Redimensionner** une barre : faites glisser son début ou sa fin. Seule cette date change.

Le glisser se cale sur le jour aux échelles Jour et Semaine, sur la semaine aux échelles Mois et Trimestre.

Quand le ticket déplacé a des affectations, une fenêtre demande **Ce qui se déplace** :

- **Les dates et ses affectations** : les segments d’affectation bougent aussi. Sous **Comment les affectations se déplacent**, choisissez **Jours calendaires** (mêmes jours de la semaine) ou **Jours ouvrés** (autant de jours ouvrés de chaque ressource que le début du ticket, en sautant week-ends, jours fériés et jours d’absence). La fenêtre liste les **Affectations déplacées** ;
- **Les dates seulement** : les affectations restent ; celles qui sortent des dates du ticket sont signalées sur le ticket.

Déplacer les affectations demande la permission **Affecter des ressources** ; sans elle, seules les dates changent. Si le déplacement surcharge une ressource, la fenêtre le dit : selon le réglage de l’organisation, le déplacement est refusé (sauf si vous pouvez forcer la surcharge), ou enregistré avec la surcharge signalée. Voir [Ressources et charge](workload.md#surcharges).

Si quelqu’un a modifié le ticket entre-temps, le déplacement est refusé et le Gantt montre le ticket tel qu’il est maintenant.

## Tracer une dépendance

Faites glisser la poignée située juste après la fin d’une barre ou d’un jalon jusqu’à un autre ticket : celui-ci devient le successeur. La fenêtre **Nouvelle dépendance** demande le **Décalage (jours ouvrés)** ; choisissez **Ajouter**. La dépendance est enregistrée comme un lien **Bloque** entre les deux tickets.

## Utiliser le clavier

La liste de gauche est une grille : une ligne à la fois a le focus, est entourée sur la frise et est lue avec sa clé, son titre, ses dates, son responsable et ses dépendances. Choisissez le bouton clavier au-dessus du diagramme, ou appuyez sur `?`, pour afficher les **Raccourcis clavier**.

| Touche | Action |
| --- | --- |
| ↑ ↓ | Le ticket précédent ou suivant |
| Page préc., Page suiv. | Une page de tickets plus haut ou plus bas |
| Début, Fin | Le premier ou le dernier ticket |
| ← → | Avance ou recule le ticket d’un pas (un jour, ou une semaine aux échelles Mois et Trimestre) : prévisualisé, pas encore enregistré |
| Maj + ← → | Déplace seulement sa date de fin |
| Entrée | Enregistre le déplacement prévisualisé, comme un glisser-déposer ; sans déplacement, ouvre le ticket ou le projet |
| Échap | Remet le ticket en place |
| D, Maj + F10, Menu | Ses dépendances |

La fenêtre des dépendances d’un ticket a deux listes : **Attend** (ses prédécesseurs) et **Attendu par** (ses successeurs), où les dépendances **Non respectées** sont signalées. Supprimez-en une avec le bouton à côté, ou choisissez **Ajouter une dépendance** : indiquez si **Le ticket choisi** **Est un prédécesseur** ou **Est un successeur**, trouvez-le par sa clé ou son titre, et donnez son décalage.

## La vue tableau

**Affichage** › **Tableau** présente les mêmes tickets sous forme de tableau accessible : clé, titre, début, fin, responsable, **Prédécesseurs (décalage)** et **Dépendances** non respectées. Si vous pouvez modifier un ticket, changez ses dates de début et de fin sur place avec les sélecteurs de date. Le tableau tient des milliers de lignes sans ralentir.

## Les calendriers et la planification

Les jours ouvrés ne sont pas les mêmes pour tous. Le calendrier de l’organisation, les calendriers de site et les exceptions propres à chaque ressource se gèrent dans **Charge** › **Calendriers** (voir [Ressources et charge](workload.md#calendriers)). En planification, ils s’appliquent ainsi :

| Quoi | Calendrier utilisé |
| --- | --- |
| Décalage d’une dépendance, début au plus tôt d’un successeur | Le calendrier de l’organisation : les jours travaillés de la capacité par défaut, moins ses jours fériés et ses jours fermés |
| Affectations déplacées en **Jours ouvrés** | Le calendrier de chaque ressource : sa capacité hebdomadaire, les jours fériés et fermetures de son site ou de l’organisation, ses propres exceptions et ses absences |
| Courbe idéale du burndown d’un sprint | Le calendrier de l’organisation (voir [Boards et sprints](boards.md)) |
| Jours d’une série récurrente | Le calendrier de la première ressource de la série (voir [Tâches récurrentes](recurring-tasks.md)) |

Les jours fériés sont calculés pour chaque année à partir d’un jeu : **France**, **France, Alsace-Moselle** (avec le Vendredi saint et la Saint-Étienne) ou **Aucun jour férié**. Un calendrier peut ajouter des jours fériés ou des jours fermés, ou marquer un jour férié comme travaillé.

Le début et l’échéance d’un ticket restent libres : vous pouvez planifier un ticket sur un week-end ou un jour férié. Les calendriers décident du décalage, de la charge des affectations et de la capacité, pas des dates que vous saisissez.
