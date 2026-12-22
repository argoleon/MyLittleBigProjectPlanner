# Suivi du temps

Vous saisissez le temps passé sur les tickets, avec une date, une durée, un commentaire et son caractère facturable, et vous réestimez le travail qui reste. Le temps passé s’affiche sur chaque ticket, votre propre temps s’affiche semaine par semaine dans **Mon temps**, et le reste à faire alimente le burndown des boards estimés en heures. Cette page explique comment saisir, modifier et consulter le temps, et comment tenir le reste à faire à jour.

In English: [Time tracking](../../en/user-guide/time-tracking.md)

## Qui peut faire quoi

| Action | Qui |
| --- | --- |
| Lire le temps saisi sur un ticket et son total | Qui voit le ticket |
| Saisir du temps sur un ticket, pour soi | Les membres qui ont **Saisir du temps** sur le projet du ticket (dans les rôles par défaut : **Contributeur**, **Chef de projet** et **Administrateur de nœud**) |
| Réestimer le reste à faire | Les membres qui ont **Saisir du temps** ou **Modifier** sur le projet |
| Modifier ou supprimer une saisie | Son auteur, tant qu’il a encore **Saisir du temps** sur le projet ; les membres qui ont **Administrer le nœud** sur le projet, et les admins de l’organisation, pour la saisie de n’importe qui |

Les admins de l’organisation ont toutes les permissions. On saisit toujours son propre temps : personne ne saisit de temps à la place de quelqu’un d’autre.

## Saisir du temps sur un ticket

1. Sur la page du ticket, choisissez **Saisir du temps**.
2. Indiquez la **Date** à laquelle vous avez travaillé. Elle vaut aujourd’hui par défaut et ne peut pas être dans le futur.
3. Saisissez la **Durée**, de 1 minute à 24 h (voir [Les durées](#les-durées)).
4. Ajoutez un **Commentaire** si besoin, par exemple « Relecture avec le marketing ».
5. Activez **Temps facturable** si ce temps compte dans ce qui est facturé au client.
6. Si vous pouvez le réestimer, vérifiez le **Reste à faire** (voir plus bas).
7. Choisissez **Enregistrer**.

La fenêtre affiche le **Temps passé sur ce ticket après saisie**. Chaque saisie ajoute une ligne à l’historique d’activité du ticket.

### Les durées

Une durée se saisit de plusieurs façons. Toutes celles-ci valent une heure et demie :

| Saisi | Compris comme |
| --- | --- |
| `1h30` | 1 heure 30 minutes |
| `1,5` | 1,5 heure (virgule décimale) |
| `1.5` | 1,5 heure (point décimal) |
| `90m` | 90 minutes |
| `1:30` | 1 heure 30 minutes |

Un nombre seul est un nombre d’heures : `2` vaut deux heures. Les durées sont conservées en minutes et affichées en heures et minutes.

### Les limites

- **24 h par personne et par jour** : toutes vos saisies d’une même date, tous tickets confondus, totalisent 24 h au plus. Au-delà, la saisie est refusée avec le message « Votre temps sur ce jour dépasserait 24 h. »
- **Pas de date future** : le temps se saisit jusqu’à votre jour présent, dans votre fuseau horaire, jamais à l’avance.
- La date est un jour du calendrier, sans fuseau horaire : une saisie faite pour un lundi reste le lundi pour tous les lecteurs.

## Le temps passé sur un ticket

Le détail du ticket affiche son **Temps passé**. L’onglet **Temps passés** liste ses saisies, de la date de travail la plus récente à la plus ancienne, avec leur auteur, leur date, leur durée, leur commentaire et la mention **Facturable**, ainsi que les totaux : **Temps passé** et **dont facturable**. Une saisie faite par l’API ou par un assistant IA porte la mention « via l’API » ou « via MCP ». Une saisie dont le compte de l’auteur n’existe plus affiche **Ancien membre**.

Si vous pouvez modifier une saisie, les boutons à côté la modifient (**Modifier le temps saisi**, mêmes champs) ou la suppriment, après confirmation. Une saisie supprimée ne compte plus dans le temps passé du ticket.

## Le reste à faire

Le **Reste à faire** est un champ de chaque ticket, en heures : votre estimation de ce qu’il reste à faire. Le burndown d’un board Scrum estimé en heures s’appuie dessus (voir [Boards et sprints](boards.md)). Il se distingue de l’**Estimation initiale**, que ce type de board additionne dans ses colonnes et ses sprints.

Il se met à jour de deux façons :

- sur la page du ticket, à côté de **Reste à faire**, choisissez **Ré-estimer le reste à faire**, saisissez la nouvelle valeur et enregistrez-la ;
- quand vous saisissez du temps, le champ **Reste à faire** de la fenêtre est prérempli avec le reste actuel moins le temps saisi, sans descendre sous zéro. Gardez cette valeur ou saisissez-en une autre. Un ticket pas encore estimé reste sans reste à faire, sauf si vous en saisissez un.

Chaque changement est conservé dans l’historique du ticket, que le burndown rejoue jour après jour.

## Mon temps

![Mon temps : la semaine en cours avec son total et son temps facturable, et les saisies de chaque jour avec leur ticket, leur commentaire et leur durée](images/time.png)

Choisissez **Mon temps** dans la navigation pour consulter le temps que vous avez saisi, semaine par semaine (du lundi au dimanche), sur les tickets que vous voyez.

- **Semaine précédente** et **Semaine suivante** passent d’une semaine à l’autre ; **Cette semaine** revient à la semaine en cours.
- L’en-tête donne le **Total de la semaine** et le temps **Facturable**.
- Les saisies sont regroupées par jour, chaque jour avec son total. Chaque saisie affiche son **Ticket** (un lien vers lui), son commentaire, sa durée et si elle est facturable.
- Les boutons d’une saisie la modifient ou la suppriment, comme sur le ticket.

Pour saisir du temps, ouvrez le ticket : **Mon temps** ne crée pas de saisie.

## Le temps saisi par les intégrations

Le temps peut aussi se saisir par l’API REST et par les assistants IA connectés via MCP, avec les mêmes règles : pour la personne dont le jeton est utilisé, 24 h par jour au plus, pas de date future. Voir [API et assistants IA](integrations.md), le [guide de l’API](../api-guide.md) et le [serveur MCP](../mcp.md).

## Ce que le suivi du temps ne fait pas

Le temps saisi n’est pas votre charge. La charge se planifie par les affectations des ressources aux tickets, en heures par jour, et se compare à la capacité (voir [Ressources et charge](workload.md#affectations)). Le suivi du temps enregistre ce qui a été passé, après coup.
