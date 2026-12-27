# Tâches récurrentes

Une tâche récurrente est une série qui se répète selon un calendrier : une réunion hebdomadaire, un rapport mensuel, une vérification quotidienne. Chaque occurrence devient un vrai ticket du projet, et la charge future de la série compte dans la charge des ressources avant même que ses tickets existent. Une série peut aussi avoir lieu à horaire fixe, ce qui réserve un créneau pour ses ressources. Cette page explique comment créer une série, comment ses occurrences deviennent des tickets, comment la modifier ou la supprimer, et ce que deviennent les occurrences manquées.

In English: [Recurring tasks](../../en/user-guide/recurring-tasks.md)

## Qui peut faire quoi

| Action | Qui |
| --- | --- |
| Voir les séries d’un projet et leurs occurrences | Qui voit le projet |
| Créer, modifier ou supprimer une série | Les membres qui ont à la fois **Créer un ticket** et **Affecter des ressources** sur le projet (dans les rôles par défaut : **Chef de projet** et **Administrateur de nœud**), et les admins de l’organisation |
| Créer une série qui surcharge une ressource, en mode bloquant | Ceux qui ont aussi **Forcer la surcharge** |

## Où trouver les séries

- Sur la page d’un projet, la carte **Tâches récurrentes** liste ses séries, chacune avec sa règle, sa période et ses ressources. Choisissez-en une pour ouvrir sa page.
- Sur la page d’une ressource, l’onglet **Tâches récurrentes** liste les séries auxquelles elle participe (voir [Ressources et charge](workload.md)).
- Sur le ticket d’une occurrence, un badge indique la série et la date de l’occurrence, avec les actions de la série.

## Créer une tâche récurrente

1. Sur la page du projet, dans la carte **Tâches récurrentes**, choisissez **Nouvelle tâche récurrente**.
2. Indiquez le **Titre** et le **Type** des tickets à créer.
3. Réglez la règle :
   - **Fréquence** : **Chaque jour**, **Chaque semaine**, **Chaque mois** ou **Chaque année**, et **Toutes les** *n* jours, semaines, mois ou années (de 1 à 99) ;
   - **Début** : le premier jour de la série ;
   - chaque semaine : les **Jours** de la semaine, par exemple lundi et jeudi ;
   - chaque mois : le même jour du mois que le début (**Le 15 du mois**), ou le même jour de la semaine dans le mois (**Le deuxième mardi du mois** ; le dernier quand le début tombe après le 28) ;
   - **Fin** : **Jamais**, **À une date** (le **Dernier jour**), ou **Après un nombre d’occurrences** (de 1 à 1 000).
4. Choisissez ce qui se passe **Si le jour n’est pas ouvré** : **Décaler au jour ouvré suivant** (par défaut), **Décaler au jour ouvré précédent**, ou **Supprimer l’occurrence**.
5. Choisissez ce qui se passe **Si une occurrence est manquée** (voir [Les occurrences manquées](#les-occurrences-manquées)).
6. Indiquez la **Durée d’une occurrence**, par exemple `3h`, `1h30` ou `90m`, ou activez l’**Horaire fixe** (voir [Les réservations de créneaux](#les-réservations-de-créneaux)).
7. Ajoutez les **Ressources** qui participent. Le calendrier de la première, marquée **(calendrier)**, décide des jours ouvrés ; sans ressource, c’est celui de l’organisation.
8. Vérifiez l’aperçu et choisissez **Créer la série**.

### L’aperçu

Pendant que vous remplissez le formulaire, **Prochaines occurrences** liste les dates à venir, avec la règle générée (au format RRULE de la RFC 5545). Chaque date peut indiquer :

- **Décalée du** suivi de sa date d’origine, quand un jour non ouvré l’a déplacée ;
- **Surcharge**, quand elle dépasse la capacité d’une ressource ;
- **Chevauche** suivi de la réservation concernée, pour une série à horaire fixe.

Pour sauter une date, choisissez le bouton qui la retire : elle rejoint la liste **Retirées :**, où **Rétablir** la remet.

Sous la liste, une ligne donne le résultat de la vérification de capacité, par exemple « Capacité vérifiée sur 12 mois : aucun conflit. » La vérification couvre toute la série jusqu’à sa fin, ou 12 mois pour une série sans fin.

### Capacité et surcharges

Une série charge ses ressources comme une affectation, et les mêmes règles de surcharge s’appliquent (voir [Ressources et charge](workload.md#surcharges)) :

- en mode bloquant, une série qui surcharge une ressource est refusée. La fenêtre liste les **Jours en conflit** ; changez les ressources, les jours ou la durée, ou, si vous pouvez forcer la surcharge, choisissez **Créer quand même** ;
- en mode avertissement, la série est créée et les jours surchargés comptent dans la charge.

## Comment les occurrences deviennent des tickets

Les occurrences deviennent des tickets à l’avance, sur une fenêtre glissante : 90 jours par défaut. Un admin de l’organisation la règle entre 7 et 365 jours avec **Occurrences créées à l’avance**, dans les paramètres de charge (voir [Administration](administration.md)). Au-delà de la fenêtre, la charge est calculée à partir de la série, pour que la heatmap et la vérification de surcharge en tiennent compte.

Chaque ticket d’occurrence :

- appartient au projet de la série, avec son titre, son type et sa priorité ;
- a le jour de l’occurrence pour début et pour échéance ;
- est assigné au membre lié à la première ressource de la série, s’il y en a un ; son rapporteur est la personne qui a créé la série ;
- donne à chaque ressource une affectation de la durée de l’occurrence ce jour-là. L’affectation est provisoire quand elle surchargerait la ressource, et aucune n’est créée un jour où la ressource ne travaille pas.

Aucune occurrence passée n’est créée. Le ticket d’une occurrence est un ticket comme un autre : on le commente, on y saisit du temps, on le fait avancer dans son workflow.

## La page d’une série

![La série Réunion d’équipe hebdomadaire : chaque semaine le lundi, de 9 h 30 à 10 h, ses ressources, et ses prochaines occurrences avec leurs tickets](images/recurring-series.png)

La page d’une série indique sa **Répétition**, sa **Période**, son **Horaire fixe** ou sa **Durée d’une occurrence**, ses choix pour les jours non ouvrés et les occurrences manquées, ses **Ressources** et son **Fuseau horaire**. En dessous, **Prochaines occurrences** et **Occurrences passées** listent chaque date avec son ticket, son statut et son assigné. Une occurrence peut être marquée **En retard**, **Non faite** ou **Détachée**.

La série est calculée dans son fuseau horaire, celui du membre qui l’a créée : un changement d’heure ne déplace jamais ses jours ni ses horaires.

## Modifier ou supprimer une série

Choisissez **Modifier** ou **Supprimer…** sur la page de la série, ou **Modifier la série…** ou **Supprimer des occurrences…** depuis le badge d’une occurrence sur son ticket. Une modification ouvre le même formulaire ; **Enregistrer les modifications…** demande ensuite à quelles occurrences elle s’applique :

| Choix | Effet |
| --- | --- |
| **Cette occurrence seulement** | Son ticket prend les nouvelles valeurs et est détaché de la série. Supprimée, sa date quitte la série. |
| **Celle-ci et les suivantes** (ou **Les occurrences à partir d’un jour**, depuis la page de la série) | La série s’arrête la veille ; une modification démarre une nouvelle série avec les nouvelles valeurs à partir de ce jour. |
| **Toutes les occurrences** | La série prend les nouvelles valeurs ; supprimée, elle disparaît. |

Dans tous les cas :

- les occurrences passées et terminées ne changent jamais, pas plus que celles déjà modifiées seules (détachées) ;
- une occurrence ouverte que la nouvelle règle ne contient plus est supprimée si personne n’a travaillé dessus ; sinon elle est conservée, détachée de la série ;
- les occurrences manquantes sont créées avec les nouvelles valeurs.

## Les occurrences manquées

Une occurrence est manquée quand son jour est passé et que son ticket est encore ouvert. Chaque série choisit ce qui se passe :

- **La laisser ouverte, marquée en retard, et alerter son responsable** (par défaut) : dès le lendemain, l’occurrence est marquée **En retard** et son assigné reçoit une notification, une seule fois ;
- **La fermer comme non faite à l’arrivée de la suivante** : dès que le jour de l’occurrence suivante arrive, l’occurrence manquée est fermée et marquée **Non faite**.

Le lendemain se compte dans le fuseau horaire de la série.

## Les réservations de créneaux

Activez l’**Horaire fixe** pour donner aux occurrences une heure plutôt qu’une durée :

- une série hebdomadaire a un créneau par jour de la semaine où elle se répète, par exemple le lundi de 9 h à 12 h et le jeudi de 14 h à 18 h ;
- une série quotidienne, mensuelle ou annuelle a un seul créneau pour **Chaque occurrence**.

Chaque occurrence réserve son créneau pour chaque ressource, et charge la journée de la ressource de la durée du créneau. Une occurrence décalée d’un jour non ouvré garde son horaire.

Deux réservations d’une même ressource ne peuvent pas se chevaucher. L’aperçu liste chaque créneau en conflit, avec la réservation qu’il chevauche et sa ressource. Une telle série ne peut pas être enregistrée, même en forçant : changez l’horaire ou les ressources, ou retirez l’occurrence.

Sans horaire fixe, une occurrence est une durée dans sa journée, comptée seulement dans la charge quotidienne.
