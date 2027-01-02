# Administration

Cette page s’adresse aux administrateurs de l’organisation, et aux administrateurs de configuration là où elle le précise. Elle couvre les membres de l’organisation, leurs invitations et leurs groupes, les rôles, les réglages d’authentification, les configurations de projet (types de ticket, champs, workflows, écrans, notifications), les réglages de charge, les surcharges forcées, les quotas, l’import de projets depuis Jira, l’export de l’organisation et les comptes de service. L’installation, les variables d’environnement et Keycloak relèvent du guide d’exploitation : voir [Membres et connexion](../operations/members-and-sign-in.md).

In English: [Administration](../../en/user-guide/administration.md)

## Qui administre quoi

Chaque membre a un rôle dans l’organisation, affiché dans la colonne **Rôle d’organisation** de la liste des membres :

| Rôle d’organisation | Ce qu’il administre |
| --- | --- |
| **Membre** | Rien au niveau de l’organisation. Ses droits sur les portefeuilles, programmes et projets viennent des rôles qui lui y sont attribués. |
| **Admin de configuration** | Les configurations de projet, et la configuration qu’utilise chaque projet. Pas les membres. |
| **Gestionnaire de ressources** | Les ressources, équipes, capacités, calendriers et absences (voir [Ressources et charge](workload.md)). Pas les membres. |
| **Admin de l’organisation** | Tout ce que décrit cette page, les portails de demandes (voir [Portails de demandes](portals.md)), ainsi que les paramètres et les accès de chaque portefeuille, programme et projet. Le travail sur les tickets passe toujours par les rôles de nœud. |

Ouvrez **Administration** depuis le menu de navigation. Les administrateurs de l’organisation voient tous les onglets ; les administrateurs de configuration ne voient que **Configurations de projet**.

## Membres et invitations

L’onglet **Membres** liste les membres et les invitations en attente. Recherchez par nom ou par e-mail, et filtrez la liste avec les puces **Internes**, **Externes** et **Invitations en attente**. La colonne **MFA** indique qui a activé la vérification en deux étapes.

![L’onglet Membres : les membres de l’organisation avec leur type, leur rôle, leurs groupes et leur statut](images/members.png)

### Inviter quelqu’un

1. Sélectionnez **Inviter**.
2. Saisissez l’**E-mail**.
3. Choisissez le **Type de compte** : **Interne** pour les personnes qui utilisent l’application, **Externe** pour un client ou un fournisseur qui n’utilise que le portail de demandes. Les comptes externes sont toujours de simples membres.
4. Choisissez le **Rôle d’organisation**, puis sélectionnez **Envoyer l’invitation**.

La personne reçoit un lien valable 7 jours. L’ouvrir crée son compte, ou ajoute l’organisation au compte qu’elle a déjà. D’ici là, l’invitation apparaît comme **Invitation envoyée**, puis **Invitation expirée**. Son menu **⋮** propose **Renvoyer l’invitation** et **Révoquer l’invitation**.

### Modifier l’accès d’un membre

Dans le menu **⋮** du membre, sélectionnez **Modifier l’accès**. Vous pouvez y changer le type de compte, le rôle d’organisation, et **Compte local** : un compte local se connecte par mot de passe même quand l’organisation impose son fournisseur d’identité, ce qui convient aux prestataires absents de votre annuaire.

**Retirer de l’organisation** fait sortir le membre aussitôt : il perd l’accès et quitte ses groupes. Son compte et ses autres organisations restent.

L’organisation garde toujours un administrateur actif : le dernier ne peut être ni rétrogradé, ni rendu externe, ni retiré.

## Groupes

Les groupes permettent d’attribuer des rôles à plusieurs membres à la fois. Ils servent aussi dans les règles des workflows (qui peut prendre une transition) et des notifications (qui un événement notifie).

- **Nouveau groupe** : un nom et une description facultative.
- **Membres** : ajoutez des membres par leur nom ou leur e-mail, ou retirez-les du groupe.
- Supprimer un groupe retire les rôles qui lui étaient attribués ; ses membres restent dans l’organisation.

## Rôles

Un rôle de nœud est un ensemble de permissions, attribué à un membre, un groupe ou un compte de service sur un portefeuille, un programme ou un projet, et hérité par tout ce qui se trouve dessous. Les rôles s’attribuent depuis les paramètres du nœud, onglet **Rattachements et droits**, carte **Accès effectifs** : voir [Portefeuilles, programmes et projets](projects.md).

L’onglet **Rôles** liste les rôles avec leur nombre de permissions et d’attributions. Chaque organisation démarre avec quatre rôles, que vous pouvez modifier ou supprimer :

| Rôle | Permissions |
| --- | --- |
| Lecteur | Voir |
| Contributeur | Voir, Créer un ticket, Modifier, Commenter, Saisir du temps |
| Chef de projet | Toutes sauf Gérer les membres et Administrer le nœud |
| Administrateur de nœud | Toutes |

Les permissions :

| Permission | Permet de |
| --- | --- |
| **Voir** | Voir le nœud, ses tickets et ses indicateurs |
| **Créer un ticket** | Créer des tickets dans ses projets |
| **Modifier** | Modifier les tickets et leur faire prendre des transitions |
| **Commenter** | Commenter les tickets |
| **Saisir du temps** | Saisir du temps sur les tickets |
| **Affecter des ressources** | Affecter des ressources aux tickets |
| **Forcer la surcharge** | Enregistrer une affectation au-delà de la capacité d’une ressource quand l’organisation refuse les surcharges |
| **Gérer les sprints** | Créer, démarrer et clôturer des sprints |
| **Gérer les boards** | Créer et modifier des boards |
| **Gérer les versions** | Créer et livrer des versions |
| **Gérer les membres** | Attribuer et retirer des rôles sur le nœud, dans la limite de ses propres permissions |
| **Administrer le nœud** | Modifier les paramètres du nœud, lui ajouter des enfants, et modérer commentaires, pièces jointes et temps saisis |

Pour créer un rôle, sélectionnez **Nouveau rôle**, renseignez son **Nom en français** et son **Nom en anglais** (au moins l’un des deux), cochez ses **Permissions**, puis **Enregistrer**. **Dupliquer** crée un nouveau rôle à partir de celui sélectionné. Une modification d’un rôle s’applique aussitôt à toutes ses attributions. Un rôle encore attribué quelque part ne peut pas être supprimé : retirez d’abord ses attributions.

## Authentification

L’onglet **Authentification** réunit la politique d’authentification, les fournisseurs d’identité et les applications OAuth.

### Politique d’authentification

| Réglage | Effet |
| --- | --- |
| **Comptes internes : connexion par le fournisseur d’identité imposée** | Les membres internes doivent passer par un fournisseur d’identité, sauf ceux marqués comptes locaux. La règle s’applique dès qu’un fournisseur est activé. |
| **Comptes locaux : vérification en deux étapes obligatoire** | Les membres qui se connectent par mot de passe doivent utiliser la vérification en deux étapes ; ceux qui ne l’ont pas l’activent à leur prochaine connexion. |
| **Portail : connexion par mot de passe** | Les comptes externes du portail de demandes peuvent se connecter par mot de passe. |
| **Portail : connexion par lien envoyé par e-mail** | Les comptes externes du portail de demandes peuvent se connecter par un lien reçu par e-mail. |
| **Les applications peuvent s’enregistrer seules pour OAuth** | Des applications, comme les assistants IA, peuvent se connecter sans que vous les enregistriez d’abord (activé par défaut). Chaque membre autorise toujours chacune d’elles. |
| **Durée maximale des tokens d’API** | De 1 à 365 jours (365 par défaut). Les jetons déjà créés gardent leur expiration. |

Sélectionnez **Enregistrer** pour appliquer la politique. Les mots de passe comptent au moins 12 caractères ; ce n’est pas un réglage.

### Fournisseurs d’identité

Pour que les membres se connectent avec Entra ID, Google, Okta, Keycloak ou un autre fournisseur OIDC, sélectionnez **Ajouter un fournisseur** et renseignez :

- **Nom sur le bouton** : la page de connexion affiche « Continuer avec » suivi de ce nom ;
- **URL de l’émetteur**, **Identifiant client** et **Secret client**, fournis par le fournisseur ;
- **Claim de l’e-mail** : `email` (vérifié par le fournisseur), ou un claim de l’annuaire comme `upn` ;
- **Activé sur la page de connexion**.

Déclarez chez le fournisseur l’URI de redirection qu’affiche la fenêtre, puis sélectionnez **Tester la connexion** dans la liste des fournisseurs. Les membres sont reconnus par leur e-mail : invitez-les d’abord, personne n’est créé à la connexion. Les annuaires SAML et LDAP passent par Keycloak, que l’exploitant met en place : voir [Membres et connexion](../operations/members-and-sign-in.md).

### Applications OAuth

La carte **Applications OAuth** liste les applications autorisées à demander un accès aux membres, y compris celles **Enregistrée d’elle-même**. Pour en ajouter une, sélectionnez **Enregistrer une application** : un **Nom** affiché aux membres, un **Type** (**Publique** pour une application de bureau, mobile ou web, ou un client MCP ; **Confidentielle** pour une application serveur, qui reçoit un secret affiché une seule fois) et ses **URI de redirection**. Supprimer une application arrête tous les accès que les membres lui ont donnés. La façon dont les membres autorisent les applications est décrite dans [API et assistants IA](integrations.md).

## Configurations de projet

Une configuration de projet regroupe les types de ticket, champs, workflows, écrans, notifications et automatisations des projets qui la partagent. Les administrateurs de l’organisation et les administrateurs de configuration les gèrent dans **Administration** › **Configurations de projet**. Chaque organisation a une configuration **Par défaut**, que reçoivent les nouveaux projets.

La liste affiche chaque configuration avec sa version publiée, le nombre de projets qui l’utilisent, et une puce comme **Brouillon non publié · 2 modifications** quand des modifications attendent. **Nouvelle configuration** en crée une ; une configuration peut être supprimée quand aucun projet ne l’utilise et qu’elle n’est pas celle par défaut.

### Brouillon et versions publiées

Les projets utilisent toujours la version publiée de leur configuration. Chaque modification va d’abord dans un brouillon : vous pouvez préparer plusieurs modifications et les publier ensemble.

1. Ouvrez la configuration et faites vos modifications dans ses onglets.
2. Sélectionnez **Publier les modifications**. La fenêtre liste les projets auxquels s’applique la nouvelle version.
3. Si le brouillon retire un type ou un statut que des tickets utilisent encore, sélectionnez **Faire correspondre et migrer**, choisissez le nouveau type ou statut de chacun, puis confirmez la migration. Elle s’exécute en tâche de fond ; la nouvelle version est publiée une fois tous les tickets migrés, et l’historique de chaque ticket conserve ses anciennes valeurs.

Un workflow qui pose problème (aucun statut, pas de statut initial, un statut auquel rien ne mène, une transition répétée) affiche **À corriger avant publication** et bloque la publication tant qu’il n’est pas corrigé. **Abandonner le brouillon** supprime toutes les modifications non publiées.

**Dupliquer** crée une nouvelle configuration à partir de la version publiée, sans ses projets ni son brouillon.

### Types de ticket

L’onglet **Types** liste les types de ticket dans leur ordre. Chaque type a un **Libellé**, un **Identifiant** qui ne pourra plus changer, une **Icône**, une **Couleur**, ses **Types parents autorisés** (aucun : ses tickets restent au sommet) et le **Workflow** qu’il suit. Un **Type sous-tâche** se place toujours sous un ticket d’un type parent. Un **Type jalon** donne des tickets d’un seul jour, représentés par un losange sur le Gantt.

### Champs

L’onglet **Champs** liste les champs système et les champs personnalisés. **Nouveau champ** propose texte court, texte long riche, nombre, case à cocher, date, date et heure, liste simple, liste multiple, liste en cascade, utilisateur, groupe, étiquettes, URL et lien vers un ticket. Choisissez les types de ticket qui affichent le champ, puis définissez ses **Règles par type et par étape** : cliquez une case pour passer de **Masqué** à **Visible**, puis **Obligatoire**, à la création et dans chaque statut du workflow. Une valeur de liste que vous ne proposez plus peut être désactivée : les tickets qui l’ont la conservent.

#### Champs calculés

Un champ nombre, texte court, date ou case à cocher peut être calculé : activez **Champ calculé** à l'ajout du champ, puis écrivez sa **Formule**. Les suggestions complètent les champs et les fonctions pendant la saisie. Personne ne saisit la valeur : elle suit les autres champs du ticket.

| Pour obtenir | Écrivez |
| --- | --- |
| Le nombre de jours entre deux dates | `due - start` |
| Une date, une semaine avant l'échéance | `due - 7` |
| Un score à partir de deux champs nombre | `round(value / effort, 1)` |
| Une case pour le travail urgent | `priority = "highest" or due - start < 3` |
| Un texte | `upper(priority) & " : " & summary` |

- Les champs s'écrivent avec leur **Identifiant** ; `summary`, `priority`, `start` et `due` désignent le résumé, la priorité, le début et l'échéance, que tout ticket possède.
- `and`, `or` et `not` combinent des conditions, `&` assemble des textes, `if(condition, oui, non)` choisit, et `ifEmpty(valeur, autre)` remplace une valeur vide. Sinon, une valeur vide donne un résultat vide.
- Des listes, des utilisateurs et des textes riches, on peut seulement savoir s'ils sont vides, avec `isEmpty(champ)`.

Avant d'enregistrer, **Essayer** vérifie la formule ; avec la clé d'un ticket, il montre aussi la valeur que le ticket aurait. Une erreur est expliquée et sélectionnée dans la formule. Les tickets sont recalculés en arrière-plan une fois la configuration publiée. Un champ lu par une formule ne peut pas être retiré tant que cette formule n'a pas changé.

#### Valeurs d’une source externe

Les valeurs d’une liste simple ou multiple peuvent venir d’un autre outil : activez **Valeurs données par une source externe** à l’ajout du champ, puis choisissez la **Source**. Les administrateurs de l’organisation gèrent les sources (voir [Sources](#sources)). La liste suit alors sa source, sans nouvelle version de la configuration. Ce choix ne change plus ensuite.

### Workflows

L’onglet **Workflows** montre, pour chaque workflow, les types de ticket qui le suivent, son diagramme, et les tableaux de ses statuts et de ses transitions. Le diagramme et les tableaux montrent le même brouillon : modifiez l’un ou l’autre.

![L’onglet Workflows d’une configuration de projet : le workflow standard avec son graphe, ses statuts et ses transitions](images/workflows.png)

- **Ajouter un statut** : un libellé, une **Catégorie** (**À faire**, **En cours** ou **Terminé**, sur laquelle s’appuient boards, avancement et burndown), un **Libellé sur le portail** que voient les demandeurs, et s’il est le statut initial des nouveaux tickets.
- **Ajouter une transition** : son nom, **De** (un statut, ou **Tous les statuts**) et **Vers**.

Sur le diagramme :

| Pour | À la souris ou au doigt | Au clavier |
| --- | --- | --- |
| Déplacer un statut | Le faire glisser | Le sélectionner avec Tab, puis les flèches (avec Maj, de plus grands pas) |
| Relier deux statuts | Faire glisser le point à droite du premier sur l’autre | Entrée sur le statut, puis **Ajouter une transition depuis ce statut** |
| Modifier ou retirer un statut ou une transition | Le sélectionner | Entrée |
| Annuler la dernière modification | **Annuler** | Ctrl+Z |

Les positions que vous donnez sont gardées avec le workflow, publiées et copiées avec lui ; **Disposition automatique** les recalcule. Un statut ou une transition qui pose problème est entouré en rouge. **Annuler** revient sur les modifications faites depuis que vous avez ouvert le workflow, tant que personne n’a changé la même chose. Un retrait demande une confirmation et ne peut pas être annulé, ni ce qui le précède.

Chaque transition peut porter des règles :

| Règle | Effet |
| --- | --- |
| **Qui peut la prendre** | Des rôles de nœud sur le projet, ou des groupes ; l’un d’eux suffit. Sans aucun, quiconque peut modifier le ticket la prend. **Combiner d’autres conditions** permet d’en demander plus, voir ci-dessous. |
| **Champs obligatoires** | La transition est refusée, en les nommant, tant que l’un de ces champs est vide. |
| **Post-fonctions** | Exécutées dans l’ordre quand la transition est prise : **Assigner le ticket**, **Renseigner un champ**, **Vider un champ** ou **Ajouter un commentaire**. |
| **Écran de transition** | Un écran affiché avant que la transition s’exécute. |

**Combiner d’autres conditions** ajoute aux conditions sur les personnes des conditions sur le ticket : la valeur d’un champ, le responsable, le rapporteur, le statut des sous-tâches ou des tickets liés. Pour chaque groupe, choisissez **Toutes** ou **Une au moins** ; **Ajouter un groupe** place un groupe dans un autre. Les rôles et groupes déjà choisis sont conservés, et **Proposée quand** résume le tout en toutes lettres.

Une transition n’est proposée que si ses conditions sont remplies. Si elle est tout de même refusée, parce que le ticket a changé entre-temps par exemple, le message nomme ce qui n’est pas rempli. Les administrateurs de l’organisation remplissent toujours ce qui est demandé aux personnes, jamais ce qui est demandé au ticket. Les valeurs saisies dans l’écran de transition ne comptent pas : le ticket est jugé tel qu’il était avant.

Le Workflow standard de la configuration par défaut a cinq statuts, À faire, En cours, En revue, Terminé et Annulé, et cinq transitions : Démarrer (de À faire à En cours), Passer en revue (de En cours à En revue), Refuser (retour à En cours), Valider (de En revue à Terminé) et Annuler (de tout statut vers Annulé).

### Écrans

L’onglet **Écrans** définit les champs affichés, dans leur ordre, à la création d’un ticket (**Création**), à sa consultation (**Consultation**) ou lors d’une transition (**Transition**). Un écran est général, ou propre à un type de ticket, qui l’utilise alors au lieu de l’écran général. Glissez les champs sur l’écran ou ajoutez-les depuis la liste, et vérifiez le résultat dans l’**Aperçu**. Les règles des champs priment : un champ masqué n’est pas affiché, et un champ obligatoire absent de l’écran est ajouté à la fin.

### Notifications

L’onglet **Notifications** indique qui chaque événement d’un ticket notifie sur les projets qui utilisent la configuration : les personnes du ticket (rapporteur, assigné, observateurs, personnes mentionnées), des rôles de nœud sur le projet, des groupes et des membres. Les événements sont **Ticket créé**, **Ticket assigné**, **Statut modifié**, **Commentaire ajouté**, **Mention d’une personne**, **Conflit d’absence** et **Occurrence récurrente en retard**. L’auteur d’une modification n’en est jamais notifié, et chaque membre peut couper des événements dans ses propres préférences.

### Automatisations

L’onglet **Automatisations** liste les règles qui agissent d’elles-mêmes sur les tickets. Chaque règle dit ce qui la déclenche, la condition que le ticket doit remplir, et ce qui est fait alors.

| Partie | Ce que vous choisissez |
| --- | --- |
| **Quand** | Un ticket est créé, un champ change, un statut est atteint, un commentaire est ajouté, ou une planification : chaque jour, certains jours de la semaine ou un jour du mois, à une heure du fuseau de l’organisation. |
| **Si** | Une requête, comme dans la recherche, à laquelle le ticket doit répondre. Facultative, sauf pour une planification : elle choisit les tickets, 500 au plus à chaque fois. `currentUser()` est refusé, car personne n’exécute la règle. |
| **Alors** | 1 à 10 actions, dans l’ordre : renseigner ou vider un champ, prendre une transition, affecter, commenter, créer un ticket, notifier. Dans les textes, `{ticket}` est la clé du ticket et `{title}` son résumé. |

Les règles suivent le brouillon de la configuration : une règle ajoutée ou modifiée s’exécute une fois publiée. L’interrupteur de la liste fait exception : il désactive ou réactive une règle aussitôt, pour tous les projets de la configuration. Une planification dont l’heure est déjà passée au moment de publier commence au jour suivant où elle tombe.

Les règles agissent sous le nom **Automation**, qui n’a aucun rôle. Une transition réservée à certains rôles ou groupes la refuse donc, de même qu’une transition qui affecte le ticket à la personne qui la prend. Les champs obligatoires d’une transition doivent être renseignés, au besoin par une action précédente de la règle. Si une action ne peut pas être faite, aucune ne l’est.

**Essayer sur un ticket** dit ce que ferait une règle sur un ticket, et pourquoi elle échouerait, sans rien modifier ni notifier personne. Vous tenez la place de l’auteur de la modification.

Le **journal**, sous la liste, garde les exécutions pendant 30 jours :

| Résultat | Signification |
| --- | --- |
| **Faite** | Les actions ont été faites, ou le ticket était déjà ainsi. |
| **Échouée** | Une action n’a pas pu être faite ; le journal dit laquelle et pourquoi. Rien n’a changé. |
| **Arrêtée** | Plus de 5 règles à la suite se déclenchaient les unes les autres : sans doute une boucle. |
| **Limite atteinte** | L’organisation avait utilisé toutes ses exécutions de l’heure, 2 000 sauf réglage de votre exploitant. |

Une règle dont la condition n’est pas remplie ne s’exécute pas et n’est pas au journal. L’historique d’un ticket nomme la règle à l’origine de chaque modification.

### Attribuer une configuration à un projet

L’onglet **Projets** d’une configuration liste les projets qui l’utilisent. **Détacher** donne à un projet sa propre copie de la configuration : les modifications suivantes de l’original ne le concernent plus.

Pour faire passer un projet à une autre configuration, ouvrez les paramètres du projet, onglet **Configuration**, choisissez la **Configuration** et sélectionnez **Déplacer le projet**. Le projet utilise aussitôt la version publiée de sa nouvelle configuration. Seuls les administrateurs de l’organisation et de configuration peuvent le faire ; un projet archivé garde sa configuration jusqu’à sa restauration.

## Réglages de charge

L’onglet **Charge** vaut pour toute l’organisation :

- **Capacité par défaut** : heures par jour de la semaine pour chaque ressource sans période de capacité (7 heures du lundi au vendredi au départ).
- **Tolérance** : charge acceptée au-delà de la capacité avant qu’un jour soit en surcharge, de 0 à 100 % (0 % au départ).
- **Quand une affectation surcharge une ressource** : **La refuser** (par défaut ; les membres ayant **Forcer la surcharge** peuvent passer outre) ou **L’accepter avec une alerte**.
- **Compter les affectations provisoires dans le contrôle de surcharge** (activé au départ).
- **Occurrences créées à l’avance** : combien de jours à l’avance chaque occurrence d’une série récurrente devient un ticket, de 7 à 365 (90 au départ).

L’effet de ces réglages sur les affectations est décrit dans [Ressources et charge](workload.md) et [Tâches récurrentes](recurring-tasks.md).

## Surcharges forcées

L’onglet **Surcharges forcées** liste, des plus récentes aux plus anciennes, chaque affectation enregistrée au-delà de la capacité et de la tolérance d’une ressource par un membre autorisé à forcer la surcharge : la date, le ticket, la ressource, qui l’a forcée et les jours en surcharge. Chacune figure aussi dans l’historique du ticket.

## Thèmes

L’onglet **Thèmes** contient les thèmes proposés à tous les membres de l’organisation, 50 au plus. **Nouveau thème** en crée un à partir d’une couleur principale et d’un accent (**Simple**), ou couleur par couleur pour les modes clair et sombre (**Avancé**) ; les couleurs qui rendraient le texte difficile à lire sont refusées. Le **Thème par défaut** est celui que voient les membres qui n’ont pas choisi de thème : **Standard**, **Anguleux** ou l’un de vos thèmes. Chacun peut choisir un autre thème, ou créer les siens dans **Mon compte**.

Une modification est visible à la prochaine ouverture de l’application. Quand vous supprimez un thème, ceux qui l’utilisaient retrouvent le thème par défaut ; s’il s’agissait du thème par défaut, le thème standard le remplace. Les portails de demandes gardent leur propre couleur de marque.

## Quotas

L’onglet **Quotas** affiche les limites en vigueur : les requêtes à l’API par minute (pour tous les jetons et applications de l’organisation ensemble, pour chaque jeton ou application, pour chaque personne dans l’interface web, et pour les requêtes sans connexion) et le stockage des pièces jointes utilisé. Au-delà d’une limite, les requêtes sont refusées un moment. L’administrateur de la plateforme fixe les quotas : adressez-vous à lui pour en modifier un.

## Sources

L’onglet **Sources** contient les listes tenues dans d’autres outils, comme les clients, les sites ou les produits, qui alimentent les champs des configurations de projet. Seuls les administrateurs de l’organisation le voient.

1. Choisissez **Ajouter une source** et son **Type de source** : une **Adresse qui répond en JSON** ou un **Fichier CSV**.
2. Pour une adresse, saisissez-la, puis l’**Emplacement de la liste** dans la réponse : `data.items` pour `{"data": {"items": […]}}`, rien si la réponse est elle-même la liste. Si elle demande une autorisation, saisissez l’**En-tête Authorization** complet, comme `Bearer …`. Pour un fichier, choisissez-le : sa première ligne nomme les colonnes.
3. Nommez la **Clé**, la colonne ou la propriété qui identifie une valeur pour de bon, et le **Libellé**, celle que l’on voit.
4. Choisissez **Tester** : les premières valeurs s’affichent, ou la raison pour laquelle la source est illisible.
5. Choisissez la fréquence de lecture d’une adresse, puis **Enregistrer**.

- Un nouveau libellé renomme la valeur partout. Une valeur disparue de la source n’est plus proposée ; les tickets qui l’ont la gardent, marquée **obsolète**. Tout repose sur la clé : prenez un code, pas un nom qui peut changer.
- La liste montre la dernière lecture de chaque source et les lignes ignorées. Depuis sa ligne, vous pouvez lire une adresse tout de suite ou envoyer un nouveau fichier.
- Quand une source est illisible, ses dernières valeurs restent et les administrateurs de l’organisation reçoivent un email. L’onglet dit pourquoi et depuis quand ; une adresse est réessayée dans l’heure.
- Une source qui ne donne plus aucune valeur est considérée en échec : rien ne devient obsolète par accident.
- Une source ne peut pas être supprimée tant qu’un champ l’utilise, dans la version publiée ou le brouillon d’une configuration.

## Import

L’onglet **Import** reprend dans l’organisation les projets et les tickets d’un site Jira Cloud. Rien n’est créé avant que vous lanciez l’import à la dernière étape, et vous pouvez quitter la page à tout moment : l’import se retrouve dans l’onglet.

1. Choisissez **Nouvel import**, puis **Ajouter une connexion** : l’adresse du site, l’email d’un compte Atlassian et l’un de ses jetons d’API, créé dans les paramètres de sécurité de ce compte. L’import lit ce que voit ce compte. **Enregistrer et tester** liste les projets qu’il lit.
2. Choisissez les projets (20 au plus), puis **Lire les tickets**.
3. Relisez la correspondance :
   - la **Configuration de projet** qu’utilisent les projets importés ;
   - où va chaque projet : **Un nouveau projet**, où les tickets gardent leurs numéros, ou **Un projet existant** de cette configuration, où ils sont numérotés à la suite des siens ;
   - l’équivalent de chaque type et de chaque statut, tous obligatoires ;
   - ce que devient chaque champ : un champ existant, la date de début, ou **Créer ce champ**. Un champ à créer est ajouté à la configuration, qui est alors publiée : il apparaît dans tous ses projets. Publiez ou abandonnez d’abord le brouillon de la configuration ;
   - les priorités, et les membres que sont les personnes de Jira. Aucun compte n’est créé pour une personne sans membre.
4. **Enregistrer et vérifier** montre ce que fera l’import : les tickets et les liens à créer, les tickets non repris, et ce qui ne peut pas être représenté. Revenez avec **Modifier la correspondance** autant de fois que nécessaire.
5. **Lancer l’import**. Personne n’est notifié. À la fin, le rapport donne ce qui a été créé et mène aux projets.

Les tickets arrivent avec leur état actuel, leur description, leurs champs, leur parent et leurs liens, sans leur historique passé. Leur page affiche leur clé Jira, avec un lien vers l’original.

Leurs commentaires, temps saisis et fichiers suivent, avec leur auteur et leur date d’origine. Une personne sans membre ici est affichée par son nom, suivi de « (sans compte) ». Les commentaires sont marqués **Interne**, sauf ceux que le demandeur voyait dans un projet de service de Jira, marqués **Public (portail)**. Le rapport signale les commentaires et les temps réservés à certaines personnes dans Jira : ici, tous ceux qui voient le ticket les voient. Les fichiers sont copiés en dernier, et chacun peut être téléchargé une fois analysé par l’antivirus. Un fichier trop volumineux, ou au-delà du quota de stockage, n’est pas repris et figure dans le rapport.

Un import qui s’arrête dit pourquoi : un jeton refusé, une source qui ne répond pas, une configuration qui a changé. Une fois la cause corrigée, choisissez **Reprendre** : il continue où il s’est arrêté et ne crée rien en double. Un import inachevé et laissé de côté pendant 30 jours est supprimé.

## Export

L’onglet **Export** réunit toutes les données de l’organisation dans une archive : projets (confidentiels compris), tickets, commentaires, pièces jointes, charge, temps saisis, membres et réglages, dans un format ouvert (JSON). Les mots de passe, jetons et autres secrets n’y sont pas.

1. Choisissez **Exporter l’organisation**. L’archive est préparée en arrière-plan : vous pouvez quitter la page.
2. Un e-mail vous prévient quand elle est prête. De retour dans l’onglet **Export**, choisissez **Télécharger**.

La dernière archive peut être téléchargée pendant 7 jours par tous les administrateurs de l’organisation, puis elle est supprimée ; un nouvel export la remplace. Elle contient des données personnelles : gardez-la en lieu sûr. Son contenu est décrit dans [Exporter une organisation](../operations/organization-export.md).

## Comptes de service

Un compte de service permet à une automatisation (un import ERP, une chaîne d’intégration continue) d’appeler l’API sous son propre nom, plutôt qu’avec le jeton personnel d’un membre. Il ne se connecte jamais à l’application, et ce qu’il fait apparaît sous son nom dans l’historique.

1. Dans **Comptes de service**, sélectionnez **Nouveau compte de service** : un **Nom**, une **Description** et un **Rôle dans l’organisation**, qui limite les portées de ses jetons.
2. Donnez-lui des rôles sur les nœuds où il travaille, depuis leur carte **Accès effectifs**, comme à un membre.
3. Sélectionnez **Jetons**, puis **Nouveau jeton** : un nom, ses scopes et son dernier jour de validité. Copiez aussitôt la valeur : elle n’est affichée qu’une fois.

Désactiver un compte de service fait refuser ses jetons dès leur prochain appel ; vous pourrez le réactiver plus tard. La révocation d’un jeton est définitive. Les jetons personnels sont décrits dans [API et assistants IA](integrations.md).
