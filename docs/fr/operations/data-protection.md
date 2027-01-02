# Protection des données (RGPD)

[Guide d’exploitation](README.md) › Protection des données

Ce que l’application garde, combien de temps, et ce que l’exploitant doit savoir pour répondre aux personnes dont elle détient les données (spécification §14). L’organisation qui exploite l’installation est responsable de traitement de ces données.

## Conservation

| Données | Conservation | Réglage |
| --- | --- | --- |
| Données métier (tickets, commentaires, temps, pièces jointes…) | Sans limite, jusqu’à leur suppression par les utilisateurs ou l’organisation | |
| Journaux techniques, qui contiennent les adresses IP des clients | 6 mois par défaut dans Loki (profil `observability`), puis supprimés ; sur l’hôte, rotation par taille | `LOG_RETENTION` ; `LOG_MAX_SIZE`, `LOG_MAX_FILES` |
| Traces et métriques | 14 et 15 jours (profil `observability`) | `TRACE_RETENTION`, `PROMETHEUS_RETENTION` |
| Limites de débit et tentatives de connexion par adresse (Valkey) | La durée de leur fenêtre, une heure au plus | |
| Sessions (Valkey) | Jusqu’à leur fin : 8 heures d’inactivité, 3 jours au plus | `SESSION_IDLE_MINUTES`, `SESSION_MAX_AGE_HOURS` |
| Exports de données personnelles | 15 minutes | |
| Exports de listes (CSV, Excel) | 24 heures | |
| Tickets lus par un import, avant leur création | Jusqu’à la fin ou l’abandon de l’import ; 30 jours au plus après sa dernière modification | |
| Noms et emails des personnes d’un import | Avec l’import, dans sa correspondance et son rapport | |
| Archive d’une organisation entière | 7 jours, la dernière seulement | |
| Sauvegardes de la base | `BACKUP_RETENTION_FULL` semaines (4), plus une semaine au plus | `BACKUP_RETENTION_FULL` |
| Fichiers supprimés, dans la sauvegarde des fichiers | `FILES_BACKUP_RETENTION_DAYS` jours (35) | `FILES_BACKUP_RETENTION_DAYS` |

La base ne contient aucune adresse IP. Gardez `LOG_RETENTION` limitée : 6 mois suivent la recommandation de la CNIL pour ces journaux.

## Droit d’accès

Les membres exportent leurs données personnelles en JSON dans Mon compte : le worker les rassemble, et l’export se télécharge pendant 15 minutes.

## Portabilité d’une organisation

Un administrateur de l’organisation, ou le super administrateur de la plateforme, exporte toutes les données et tous les fichiers d’une organisation dans une archive, sans aucun secret : voir [Exporter une organisation](organization-export.md).

## Droit à l’effacement

L’effacement anonymise le compte : son nom, son email, son mot de passe, ses préférences et ses thèmes personnels sont supprimés, il quitte toutes ses organisations, et son auteur apparaît désormais comme « Utilisateur supprimé n° N », historique compris. Le contenu est gardé, sauf si la personne demande aussi la suppression de ses commentaires.

- **Par le membre**, dans Mon compte : avec son mot de passe, ou, pour un compte qui n’en a pas, après s’être connecté par son organisation moins de 10 minutes avant, et en tapant son email.
- **Par un administrateur de l’organisation**, dans Administration › Membres : retire le membre de cette organisation seulement.
- **Par le super administrateur de la plateforme**, pour un compte global : **Plateforme** › **Comptes**, le retrouver par son e-mail, puis **Effacer le compte** (`POST /api/v1/platform/accounts/{id}/erasure`). La recherche d’un compte est journalisée avec la cible de journal `audit`.

Chaque effacement est journalisé avec la cible de journal `audit`.

Un import garde le nom des auteurs qui n’ont pas de compte ici, sur leurs commentaires, leurs temps saisis et leurs fichiers. Il n’y a pas de compte à effacer pour eux : supprimez ce qui porte leur nom. Les faire correspondre à un membre avant l’import l’évite.

## Ce qui reste dans les sauvegardes

**Les données effacées ou supprimées restent dans les sauvegardes jusqu’à leur rotation.** Les sauvegardes de la base les gardent `BACKUP_RETENTION_FULL` semaines, un peu plus d’un mois avec les valeurs par défaut ; la sauvegarde des fichiers garde les fichiers supprimés `FILES_BACKUP_RETENTION_DAYS` jours (35). Informez de ce délai les personnes qui demandent l’effacement. Les sauvegardes sont chiffrées et seul l’exploitant peut les lire.

Après une restauration, un compte effacé après l’instant de la sauvegarde revient. Effacez-le à nouveau : le journal d’audit (cible `audit`, gardé avec les journaux) liste les effacements depuis.

## Supprimer une organisation

Quand le super administrateur de la plateforme supprime une organisation, elle cesse aussitôt de répondre, puis le worker supprime toutes ses données en arrière-plan, et les comptes qui n’appartenaient qu’à elle. Ses données restent elles aussi dans les sauvegardes jusqu’à leur rotation. Pour en garder une copie, [exportez l’organisation](organization-export.md) et téléchargez d’abord l’archive : elle est supprimée avec l’organisation.
