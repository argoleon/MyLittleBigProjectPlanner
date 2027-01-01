# Guide utilisateur

Comment utiliser My Little Big Project Planner : tickets, boards, planification, charge, portails et tableaux de bord. Le menu d’aide de l’application (**Aide**, dans la barre du haut) ouvre ce guide dans la version installée pour votre organisation.

In English: [User guide](../../en/user-guide/README.md)

| Page | Contenu |
| --- | --- |
| [Portefeuilles, programmes et projets](projects.md) | La hiérarchie, la page d’un nœud, la météo, les accès, l’archivage, les versions |
| [Tickets](tickets.md) | Créer et modifier des tickets, commentaires, pièces jointes, liens, sous-tâches et epics, historique, modifications groupées, exports |
| [Recherche et filtres](search.md) | Le langage de requête, les filtres enregistrés et leur partage, l’export d’une liste |
| [Boards et sprints](boards.md) | Boards Kanban et Scrum, backlog, sprints, burndown et vélocité |
| [Planification et Gantt](gantt.md) | Dates, dépendances, diagramme de Gantt, calendriers |
| [Ressources et charge](workload.md) | Ressources, équipes, absences, affectations, carte de charge, surcharges |
| [Tâches récurrentes](recurring-tasks.md) | Séries récurrentes et réservations de créneaux |
| [Suivi du temps](time-tracking.md) | Saisir son temps, Mon temps, reste à faire |
| [Tableaux de bord](dashboards.md) | Tableaux de bord, gadgets et partage |
| [Portails de demandes](portals.md) | Configurer un portail, et l’utiliser en tant que demandeur |
| [Administration](administration.md) | Membres, groupes, rôles, connexion, configurations de projet, quotas |
| [API et assistants IA](integrations.md) | Tokens d’API personnels, applications autorisées, serveur MCP |

Les personnes qui installent et exploitent l’application ont leur propre guide : [Guide d’exploitation](../operations/README.md).

## Se connecter

Votre organisation vous donne l’adresse de l’application, par exemple `https://planner.example.org`. Vous la rejoignez de l’une de ces deux façons :

- **Une invitation par e-mail.** Suivez son lien, puis choisissez votre mot de passe. Si votre organisation vous connecte par son fournisseur d’identité, l’invitation confirme seulement que vous l’avez rejointe.
- **Un compte créé par les personnes qui exploitent l’application**, qui vous donnent votre e-mail et un premier mot de passe.

Sur la page **Connexion**, saisissez votre **E-mail** et votre **Mot de passe**, puis choisissez **Se connecter**. Si votre organisation utilise un fournisseur d’identité (Microsoft Entra ID, Google, Keycloak…), choisissez plutôt **Continuer avec** suivi de son nom : vous vous connectez sur sa page et revenez connecté.

En cas d’oubli, choisissez **Mot de passe oublié ?** et saisissez votre e-mail : vous recevez un lien pour choisir un nouveau mot de passe. Changer de mot de passe déconnecte vos autres sessions.

Une session se termine après une durée d’inactivité fixée par votre organisation : vous revenez alors à la page de connexion, puis à la page où vous étiez une fois reconnecté.

### Vérification en deux étapes

La vérification en deux étapes demande, après le mot de passe, un code à 6 chiffres affiché par une application d’authentification sur votre téléphone (toute application de codes temporaires). Votre organisation peut l’exiger ; vous pouvez aussi l’activer vous-même :

1. Ouvrez le menu du compte (l’icône de compte, à droite de la barre du haut) et choisissez **Vérification en deux étapes**. Elle figure aussi sous **Sécurité** dans **Mon compte**. Saisissez votre mot de passe actuel.
2. Scannez le QR code avec votre application d’authentification, ou saisissez la clé affichée en dessous.
3. Saisissez le **Code à 6 chiffres** affiché par l’application, puis choisissez **Activer**.
4. Conservez les **Codes de secours** : **Copier** ou **Télécharger**, puis **J’ai conservé mes codes**.

Chaque code de secours sert une fois, à la place d’un code de l’application, par exemple si vous perdez votre téléphone. **Mon compte** indique combien il en reste. Pour désactiver la vérification, saisissez un code de l’application ou un code de secours ; c’est impossible quand votre organisation l’exige.

## L’écran

![La page Mes tickets, avec la navigation à gauche et le menu d’aide ouvert dans la barre du haut](images/help-menu.png)

**Le panneau de navigation**, à gauche, mène aux écrans principaux :

| Entrée | Ce que vous y trouvez |
| --- | --- |
| **Mes tickets** | Les tickets qui vous sont assignés ([Tickets](tickets.md)) |
| **Mon temps** | Le temps que vous avez saisi ([Suivi du temps](time-tracking.md)) |
| **Recherche** | Tous les tickets que vous pouvez voir, avec le langage de requête ([Recherche et filtres](search.md)) |
| **Boards** | Les boards Kanban et Scrum ([Boards et sprints](boards.md)) |
| **Gantt** | La planification des tickets d’une requête ([Planification et Gantt](gantt.md)) |
| **Charge** | Ressources, équipes, calendriers et carte de charge ([Ressources et charge](workload.md)) |
| **Portefeuilles** | Portefeuilles, programmes et projets ([Portefeuilles, programmes et projets](projects.md)) |
| **Portails** | Les portails de demandes, pour les admins de l’organisation ([Portails de demandes](portals.md)) |
| **Tableaux de bord** | Vos tableaux de bord et ceux partagés avec vous ([Tableaux de bord](dashboards.md)) |
| **Administration** | Les réglages de l’organisation, pour les administrateurs ([Administration](administration.md)) |
| **Plateforme** | Les organisations et les comptes de l’installation, pour son super administrateur seulement ([Super administrateur de la plateforme](../operations/members-and-sign-in.md#super-administrateur-de-la-plateforme)) |

L’**Accueil** est la première page après la connexion : il affiche le tableau de bord de votre choix ([Choisir son accueil](dashboards.md#choisir-son-accueil)).

Si vous appartenez à plusieurs organisations, le panneau commence par l’**Organisation** où vous êtes : choisissez-en une autre pour en changer. Les données de chaque organisation restent séparées ; changer d’organisation vous connecte à l’autre.

Sur un écran étroit, le panneau est masqué : ouvrez-le avec le bouton de menu à gauche de la barre du haut.

**La barre du haut** contient, de gauche à droite :

- la **langue** de l’interface (français ou anglais) ;
- le **thème** : le **mode** clair, sombre ou celui du système ; et le thème lui-même : **Standard**, **Anguleux** (les mêmes couleurs avec des angles presque droits), un thème de votre organisation ou l’un des vôtres (voir [Votre compte](#votre-compte)) ;
- l’**Aide** : ce **Guide utilisateur**, dans la langue de l’interface, et la **Documentation de l’API**, chacun dans un nouvel onglet ;
- la cloche des **Notifications**, avec le nombre de notifications non lues ;
- le menu du compte : **Mon compte**, **Vérification en deux étapes** et **Se déconnecter**.

Tous les écrans s’utilisent au clavier ; le premier arrêt de la touche Tab est un lien qui mène directement au contenu. Le diagramme de Gantt et la carte de charge ont aussi une vue en tableau équivalente. Le pied de chaque page renvoie à la déclaration d’accessibilité.

## Notifications

Vous êtes notifié, dans l’application et par e-mail, de ce qui vous concerne :

| Type | Quand |
| --- | --- |
| **Mentions** | Quelqu’un vous mentionne avec `@` dans une description ou un commentaire |
| **Affectations** | Un ticket vous est assigné |
| **Changements de statut** | Un ticket change de statut |
| **Commentaires** | Quelqu’un commente un ticket |
| **Nouveaux tickets** | Un ticket est créé |
| **Exports** | Un export de liste que vous avez demandé est prêt |
| **Actions groupées** | Une modification groupée que vous avez lancée est terminée |
| **Conflits d’absence** | Des heures prévues pour une ressource tombent sur son absence et sont à replanifier |
| **Occurrences en retard** | Le jour d’une occurrence récurrente est passé et elle est encore ouverte |

Pour les événements des tickets, la configuration du projet décide qui est notifié parmi le rapporteur du ticket, son assigné, ses observateurs (**Observer**, sur la page du ticket) et les personnes mentionnées ([Administration](administration.md)). Vous n’êtes jamais notifié de vos propres modifications.

La cloche ouvre **Notifications** : les plus récentes d’abord, regroupées en **Aujourd’hui**, **Cette semaine** et **Plus tôt**, filtrées par **Type de notification** et, si vous appartenez à plusieurs organisations, par **Organisation** (connecté par le fournisseur d’identité d’une organisation, vous ne voyez que les siennes). Choisir une notification ouvre ce qu’elle concerne et la marque comme lue ; **Tout marquer comme lu** remet le compteur à zéro.

Sur la même page, les **Préférences de notification** activent ou coupent chaque événement dans l’**Application** et par **Email**, pour toutes vos organisations. Le **Résumé quotidien par email** envoie un seul e-mail chaque jour ouvré à 8 h au lieu d’un e-mail par événement.

## Votre compte

![Mon compte : organisations, préférences, sécurité, tokens d’API, applications autorisées et données personnelles](images/account.png)

**Mon compte**, dans le menu du compte, regroupe :

- **Mes organisations** : les organisations auxquelles vous appartenez, l’actuelle signalée.
- **Préférences** : la **Langue** de l’interface (par défaut, celle de l’appareil) et votre **Fuseau horaire** (par défaut, celui de l’organisation). Les dates et heures s’affichent dans ce fuseau ; les dates de planification (début, échéance, absences) sont des jours du calendrier et ne se décalent jamais avec lui.
- **Thème** : le thème que vous voyez dans cette organisation. **Par défaut de l’organisation** suit le choix de vos administrateurs. **Nouveau thème** crée l’un des vôtres, 10 au plus, que vous retrouvez dans toutes vos organisations :
  - **Simple** : une **Couleur principale** et, si vous le souhaitez, un **Accent** ; les autres couleurs en sont déduites, en clair et en sombre.
  - **Avancé** : chaque couleur, pour le mode clair et pour le mode sombre. Une couleur qui rendrait le texte difficile à lire est signalée, avec le contraste attendu, et le thème ne s’enregistre qu’une fois corrigé.
  - **Angles** : arrondis ou anguleux.
- **Sécurité** : la **Vérification en deux étapes**, votre **Mot de passe** (**Changer**) et vos **Sessions actives**, que vous pouvez consulter et déconnecter une à une (**Gérer**).
- **Tokens d’API personnels** et **Applications autorisées** : voir [API et assistants IA](integrations.md).
- **Mes données personnelles** : **Exporter (JSON)** télécharge tout ce que l’application détient sur vous. **Supprimer mon compte** efface votre compte dans toutes vos organisations : votre nom et votre e-mail sont remplacés partout par « Utilisateur supprimé n° N », vos sessions sont fermées, et le contenu que vous avez créé est conservé, sauf vos commentaires si vous cochez **Supprimer aussi mes commentaires**. C’est définitif ; votre mot de passe est demandé pour confirmer (ou, avec un fournisseur d’identité, une connexion de moins de 10 minutes).

Les règles de l’organisation sur les données personnelles sont dans [Protection des données](../operations/data-protection.md).
