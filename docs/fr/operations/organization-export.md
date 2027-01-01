# Exporter une organisation

[Guide d’exploitation](README.md) › Exporter une organisation

Une organisation peut être exportée en entier : pour remettre ses données (portabilité, RGPD), ou pour les garder avant de supprimer l’organisation (spécification §3 et §14).

## Demander un export

- **Un administrateur de l’organisation**, dans **Administration** › **Export**, pour sa propre organisation.
- **Le super administrateur de la plateforme**, pour toute organisation, dans **Plateforme** › **Organisations** › l’organisation › **Export**, ou par l’API :
  1. `POST /api/v1/platform/tenants/{id}/exports` met l’export en file (`202`).
  2. `GET /api/v1/platform/tenants/{id}/exports` dit où il en est : `queued`, `running`, `ready` ou `failed`.
  3. `GET /api/v1/platform/tenants/{id}/exports/{exportId}/file` télécharge l’archive une fois prête.

Le worker écrit l’archive en arrière-plan, un export à la fois, puis prévient par e-mail la personne qui l’a demandé. Une organisation a un seul export en cours au plus (`409 tenant_export.in_progress`). Un essai qui échoue est repris deux fois, puis l’export passe à `failed` : les journaux du worker disent pourquoi.

Les jetons d’API et les applications ne peuvent pas exporter une organisation : il faut une session. Chaque demande et chaque téléchargement sont journalisés avec la cible de journal `audit`.

## Conservation

La dernière archive d’une organisation est gardée **7 jours** dans le stockage objet, puis supprimée ; une nouvelle archive la remplace. La sauvegarde des fichiers la supprime le lendemain, sans la mettre de côté comme les autres fichiers supprimés.

**Avant de supprimer une organisation**, exportez-la et téléchargez l’archive : celle-ci est supprimée avec l’organisation.

L’archive contient des données personnelles et les projets confidentiels. Gardez-la chiffrée, limitez les personnes qui peuvent la lire, et supprimez-la quand elle a servi.

## Ce que contient l’archive

Un fichier ZIP, `<slug>-export-<date>.zip` :

| Chemin | Contenu |
| --- | --- |
| `manifest.json` | Le format (`mlbpp.tenant-export.v1`), la version de l’application, l’organisation, l’instant de l’export ; pour chaque table, ses lignes, sa taille et son SHA-256 ; ce qui a été laissé de côté, et pourquoi |
| `data/<table>.jsonl` | Une table de la base, un objet JSON par ligne : projets, tickets, commentaires, historique, charge, temps saisis, membres, réglages… |
| `files/attachments/<id>/<nom>` | Les pièces jointes que l’antivirus a trouvées saines ; `<id>` est leur `id` dans `data/attachment.jsonl` |
| `files/logos/<id>.png` | Les logos des portails |

- Les données sont lues à un seul instant, donné par `snapshotAt` : ce qui change pendant l’export n’y est pas. Un fichier supprimé entre-temps figure sous `missing` dans le manifeste.
- Les dates et heures sont en UTC, au format ISO 8601.
- Aucun secret n’est exporté : ni les mots de passe, ni la vérification en deux étapes, ni les jetons, ni les secrets des fournisseurs d’identité et des applications. Ce que l’application recalcule (totaux de charge, index de recherche) et ses données temporaires sont aussi laissés de côté.
- Les comptes sont ceux des membres de l’organisation. Leurs autres organisations n’apparaissent pas.

L’archive est faite pour être lue par d’autres outils. L’application ne l’importe pas : pour restaurer une installation, utilisez les [sauvegardes](backup-and-restore.md).
