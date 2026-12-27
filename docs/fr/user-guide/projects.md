# Portefeuilles, programmes et projets

Comment le travail de votre organisation est structuré : portefeuilles, programmes et projets forment une hiérarchie, chacun avec sa page, ses indicateurs et ses paramètres. Cette page explique comment lire et construire cette hiérarchie, qui a accès à quoi, comment rendre un projet confidentiel ou l’archiver, et comment gérer les versions d’un projet.

In English: [Portfolios, programs and projects](../../en/user-guide/projects.md)

## Le fonctionnement de la hiérarchie

Chaque élément de la hiérarchie est un nœud : un portefeuille, un programme ou un projet. Seuls les projets contiennent des tickets. Les portefeuilles et les programmes regroupent des projets et cumulent leurs chiffres.

Un nœud peut être rattaché à plusieurs parents, selon ces règles :

| Nœud | Peut être rattaché à |
| --- | --- |
| Portefeuille | Un portefeuille |
| Programme | Un portefeuille ou un programme |
| Projet | Un portefeuille, un programme ou un projet |

Un nœud peut aussi rester à la racine, sans parent. Un nœud ne peut jamais être rattaché à l’un de ses propres descendants : l’application refuse tout lien qui créerait un cycle.

Chaque nœud a une clé, unique dans votre organisation :

- La clé d’un projet, comme `SITE`, préfixe les clés de ses tickets (`SITE-12`). Elle est fixée à la création et ne change jamais.
- La clé d’un portefeuille ou d’un programme, comme `NUM` ou `PORTF-RH`, le désigne dans les requêtes (`project IN descendantsOf("NUM")`, voir [Recherche et filtres](search.md)). Elle peut changer, mais les filtres qui l’utilisent cessent alors de fonctionner.

## Parcourir la hiérarchie

Ouvrez **Portefeuilles** dans le menu de navigation. La page présente le haut de la hiérarchie avec ses chiffres agrégés. Développez une ligne pour voir ce qui lui est rattaché. Un nœud rattaché à plusieurs parents apparaît sous chacun d’eux, avec la mention **Aussi rattaché à :** suivie des autres parents.

| Colonne | Ce qu’elle montre |
| --- | --- |
| **Nom** | Le nœud, avec son type |
| **Responsables** | Les personnes qui en ont la charge |
| **Statut** | **En bonne voie**, **À risque** ou **En difficulté**, tel que ses responsables l’indiquent |
| **Avancement** | La part des tickets terminés, par catégorie de statut |
| **Charge planifiée** | Les heures planifiées par les affectations |
| **Ouverts** | Les tickets pas encore terminés |
| **En retard** | Les tickets ouverts dont l’échéance est passée |

Les boutons **Actifs** et **Archivés**, en haut de la page, basculent entre les nœuds actifs et les projets archivés.

Vous ne voyez que les nœuds sur lesquels vous avez un rôle, et ce qui leur est rattaché. Un projet confidentiel auquel vous n’avez pas accès apparaît comme **Projet confidentiel**, verrouillé, sans son nom : ses chiffres comptent tout de même chez ses parents.

## La page d’un nœud

Cliquez sur un nœud pour ouvrir sa page. Le fil d’Ariane, en haut, montre ses parents.

![La page du portefeuille Services numériques : ses indicateurs, sa charge et sa capacité par mois, et le programme Expérience client qui lui est rattaché](images/portfolio.png)

La page présente :

- Quatre indicateurs : **Charge planifiée**, **Capacité consommée** (des équipes affectées), **Tickets ouverts** et **Tickets en retard**. Ils portent sur tous les projets distincts sous le nœud : un projet rattaché à deux programmes ne compte qu’une fois. Les projets archivés en sont exclus.
- **Charge et capacité** : la charge planifiée sur ses projets face à la capacité de leurs ressources, par semaine ou par mois (voir [Ressources et charge](workload.md)).
- Le tableau de ce qui lui est rattaché, avec les mêmes colonnes que la page **Portefeuilles**.

Les boutons du haut mènent au Gantt du nœud (**Gantt du portefeuille**, **Gantt du programme** ou **Gantt du projet**, voir [Planification et Gantt](gantt.md)), à ses **Boards** (voir [Boards et sprints](boards.md)), à la **Charge des équipes** et à ses **Paramètres**.

## La page d’un projet

La page d’un projet ajoute ce qui est propre aux projets : le bouton **Nouveau ticket** (voir [Tickets](tickets.md)), les **Versions** du projet (voir [Gérer les versions d’un projet](#gérer-les-versions-dun-projet)) et ses **Tâches récurrentes** (voir [Tâches récurrentes](recurring-tasks.md)).

![La page du projet Refonte du site : ses dates, ses boutons, ses indicateurs, sa charge et sa capacité, et la carte Versions](images/project.png)

## Créer un portefeuille, un programme ou un projet

Les administrateurs de l’organisation créent les nœuds à la racine. Les administrateurs de l’organisation et les membres qui administrent un nœud lui ajoutent des enfants.

1. À la racine : sur la page **Portefeuilles**, sélectionnez **Nouveau nœud**. Sous un nœud : ouvrez sa page et sélectionnez **Ajouter un enfant**.
2. Choisissez le **Type**. Sous un parent, seuls les types qu’il peut recevoir sont proposés.
3. Saisissez le **Nom** et la **Clé** : 2 à 10 majuscules et chiffres pour un projet (`SITE`), 2 à 20 majuscules, chiffres et tirets pour un portefeuille ou un programme (`PORTF-RH`), une lettre d’abord.
4. Si vous le souhaitez, indiquez les dates de **Début** et de **Fin** et ajoutez des **Responsables**.
5. Sélectionnez **Créer**. Le nœud s’ouvre sur ses paramètres, pour le compléter.

Personne ne peut ajouter d’enfant à un projet archivé.

## Modifier un nœud

Ouvrez le nœud, sélectionnez **Paramètres**, puis l’onglet **Général**. Vous pouvez modifier le **Nom**, la **Clé** (portefeuilles et programmes seulement), la **Description**, les **Objectifs**, les dates de **Début** et de **Fin**, le **Statut** et les **Responsables** (20 au plus). Sélectionnez **Enregistrer**.

Les administrateurs de l’organisation et les membres qui administrent le nœud modifient ces informations.

## Rattacher un nœud à d’autres parents

L’onglet **Rattachements et droits** des paramètres présente les **Parents** et les **Enfants** du nœud.

- Pour rattacher le nœud à un autre parent, sélectionnez **Ajouter un parent**, puis recherchez le nœud par son nom ou sa clé. Les nœuds qui ne peuvent pas devenir parents indiquent pourquoi : déjà parent, type non autorisé, lien qui créerait un cycle, ou nœud que vous n’administrez pas. Il faut administrer les deux nœuds.
- Chaque rattachement a une pondération, 100 % par défaut. Elle ne s’applique qu’aux chiffres de ce parent, par exemple pour un projet partagé à parts égales entre deux programmes. Plus haut, le nœud reste compté une seule fois.
- Pour retirer un rattachement, sélectionnez le bouton de détachement à côté du parent.

## Qui a accès

Les droits passent par des rôles attribués sur les nœuds. Un rôle est un ensemble de permissions, défini par les administrateurs de votre organisation (voir [Administration](administration.md)). Un rôle attribué sur un nœud s’applique au nœud et à tout ce qui se trouve en dessous. Avec plusieurs parents, vous recevez tous les rôles qui vous parviennent par l’un ou l’autre : les permissions s’additionnent, rien ne retire un accès.

Les permissions sont :

| Permission | Elle permet de |
| --- | --- |
| **Voir** | Voir le nœud, ses tickets et ses boards |
| **Créer un ticket** | Créer des tickets dans le projet |
| **Modifier** | Modifier les tickets, lancer leurs transitions, les lier, joindre des fichiers |
| **Commenter** | Écrire des commentaires |
| **Saisir du temps** | Saisir du temps sur les tickets |
| **Affecter des ressources** | Affecter des ressources aux tickets |
| **Forcer la surcharge** | Confirmer une affectation qui surcharge une ressource |
| **Gérer les sprints** | Planifier, démarrer et clôturer les sprints, ordonner les tickets |
| **Gérer les boards** | Créer, configurer et supprimer les boards du nœud |
| **Gérer les versions** | Créer, publier, archiver et supprimer les versions du projet |
| **Gérer les membres** | Attribuer et retirer des rôles sur le nœud |
| **Administrer le nœud** | Modifier le nœud, lui ajouter des enfants, le rattacher, l’archiver |

Une nouvelle organisation démarre avec quatre rôles, que ses administrateurs peuvent modifier : **Lecteur** (voir), **Contributeur** (voir, créer un ticket, modifier, commenter, saisir du temps), **Chef de projet** (les permissions du contributeur, plus affecter des ressources, forcer la surcharge, gérer les sprints, les boards et les versions) et **Administrateur de nœud** (toutes les permissions). Les administrateurs de l’organisation voient et gèrent tous les nœuds, quels que soient leurs rôles.

### Attribuer ou retirer un rôle

Les membres qui ont **Gérer les membres** sur un nœud voient la carte **Accès effectifs** dans l’onglet **Rattachements et droits**. Elle liste toutes les personnes qui y ont un rôle : les rôles attribués sur le nœud lui-même, et ceux hérités d’un parent, avec leur provenance.

1. Sélectionnez **Ajouter**.
2. Dans **Membre ou groupe**, recherchez par nom ou par e-mail.
3. Choisissez le **Rôle**, puis sélectionnez **Attribuer**.

Le rôle s’applique au nœud et à tout ce qui se trouve en dessous dès la prochaine page ouverte. Pour retirer un rôle attribué sur le nœud, sélectionnez la croix à côté de lui. Un rôle hérité se retire sur le nœud d’où il vient.

## Rendre un projet confidentiel

Un projet confidentiel bloque l’héritage des droits : seules les personnes qui ont un rôle attribué sur le projet lui-même y accèdent. Chez ses parents, il apparaît comme **Projet confidentiel**, sans nom ni détail, et ses chiffres comptent toujours dans leurs totaux.

Les administrateurs de l’organisation et les membres qui administrent le projet activent **Projet confidentiel** dans la carte **Confidentialité** de l’onglet **Rattachements et droits**. Un membre qui n’administre pas l’organisation doit d’abord avoir un rôle attribué sur le projet lui-même : l’application refuse un changement qui lui fermerait l’accès.

## Changer la configuration d’un projet

L’onglet **Configuration** d’un projet indique la configuration de projet qu’il utilise : ses types de ticket, champs, workflows, écrans et notifications. Les administrateurs de l’organisation et les administrateurs de configuration en choisissent une autre dans **Configuration** et sélectionnent **Déplacer le projet**. Le projet utilise aussitôt la version publiée de sa nouvelle configuration. La construction des configurations est décrite dans [Administration](administration.md).

## Archiver ou restaurer un projet

Un projet terminé s’archive depuis l’onglet **Archivage** de ses paramètres. Un projet archivé :

- passe en lecture seule : ni lui, ni ses rattachements, ni ses tickets ne peuvent plus être modifiés ;
- disparaît des listes actives et des chiffres de ses portefeuilles et programmes ;
- garde son historique, et peut être restauré à tout moment.

Les administrateurs de l’organisation et les membres qui administrent le projet sélectionnent **Archiver le projet**, puis confirment. Ses sous-projets s’archivent d’abord. Pour retrouver un projet archivé, sélectionnez **Archivés** sur la page **Portefeuilles**, ouvrez-le, puis sélectionnez **Restaurer le projet** dans le même onglet. Si son projet parent est archivé, restaurez celui-ci d’abord.

## Gérer les versions d’un projet

La carte **Versions** de la page d’un projet liste ses versions, avec leur statut, leur date et leur avancement (la part de leurs tickets terminés). Les versions archivées restent masquées tant que vous n’activez pas **Afficher les archivées**. Toute personne qui voit le projet consulte les versions et leurs notes de version ; les membres qui ont **Gérer les versions** les modifient.

| Statut | Signification |
| --- | --- |
| **Planifiée** | Non publiée, aucun ticket commencé |
| **En cours** | Non publiée, des tickets commencés ou terminés |
| **Publiée** | Publiée à sa date |
| **Archivée** | Conservée, hors de la liste |

- **Créer une version** : sélectionnez **Nouvelle version**, saisissez son **Nom** (unique dans le projet, par exemple `2.1`), une **Description** et, si vous la connaissez, la **Date de sortie** prévue, puis sélectionnez **Créer**.
- **Mettre des tickets dans une version** : sur la page du ticket, modifiez ses **Versions corrigées** (voir [Tickets](tickets.md#versions-corrigées)). Un ticket peut figurer dans plusieurs versions de son projet, pour un correctif et son report sur une version antérieure.
- **Publier une version** : dans le menu de la version, sélectionnez **Publier**. Indiquez la **Date de sortie** (aujourd’hui par défaut). S’il reste des tickets ouverts, choisissez **Les laisser dans cette version** ou **Les reporter dans une autre version** et choisissez-la parmi les versions non publiées. Sélectionnez **Publier**. **Dépublier** annule la publication.
- **Lire les notes de version** : sélectionnez **Notes de version**. Elles listent les tickets terminés, regroupés par type, dans la langue choisie dans **Langue des notes de version**. **Copier en Markdown** les copie pour un journal des modifications ou un e-mail.
- **Archiver** masque une version dont vous n’avez plus besoin ; **Désarchiver** la fait revenir. **Supprimer** retire la version de ses tickets, de façon irréversible.

Les tickets retrouvent leurs versions avec la requête `fixVersion = "2.1"` (voir [Recherche et filtres](search.md)).
