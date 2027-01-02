# Portails de demandes

Un portail de demandes offre aux clients, fournisseurs ou collègues un site simple où envoyer des demandes et en suivre l’avancement, sans accès à l’application elle-même. Chaque demande devient un ticket d’un projet. La première partie de cette page s’adresse aux admins de l’organisation qui configurent les portails ; la deuxième, aux demandeurs qui les utilisent ; la dernière, à l’équipe qui traite les demandes.

In English: [Request portals](../../en/user-guide/portals.md)

## Configurer un portail

Les portails sont gérés par les admins de l’organisation, sous **Portails** dans la navigation. La liste indique pour chaque portail son **Projet cible**, son **Accès** et son **État** (**Brouillon** ou **Publié**).

### Créer un portail

1. Choisissez **Nouveau portail**.
2. Saisissez son **Nom**, son **Adresse** (de 2 à 40 lettres minuscules, chiffres et tirets simples, comme `support-informatique`) et son **Projet cible**, dont les demandes deviennent des tickets.
3. Choisissez **Créer**.

Le portail naît en brouillon, interne, sans demandes de personnes sans compte. Il s’ouvre à l’adresse `/portal/<adresse>` du site de votre organisation, par exemple `/portal/support-informatique`.

Sa page de paramètres compte cinq onglets et, en haut, **Prévisualiser le portail** (ou **Voir le portail** une fois publié), **Publier**, **Dépublier** et **Supprimer**.

### Choisir qui y accède

Dans l’onglet **Général**, sous **Qui peut accéder au portail ?** :

| Accès | Qui atteint le portail |
| --- | --- |
| **Public** | Tout le monde, y compris les personnes sans compte si vous autorisez les demandes sans compte |
| **Authentifié** | Tout compte de l’organisation, interne ou externe |
| **Interne** | Les membres internes de l’organisation, connectés avec leur compte habituel |
| **Sur invitation** | Les seuls comptes invités sur ce portail |

Deux options complètent l’accès :

- **Autoriser les demandes sans compte** (portails publics uniquement) : le demandeur donne son adresse e-mail, une vérification anti-robot s’exécute automatiquement, et le demandeur reçoit un lien de suivi signé.
- **Inscription libre des comptes externes** (portails publics et authentifiés uniquement) : clients et fournisseurs créent leur compte en autonomie. Sinon, il leur faut une invitation.

Le même onglet modifie le nom et l’adresse (l’adresse est figée tant que le portail est publié), le projet cible (figé dès que le portail a des types de demande), et la **Limite de requêtes** : les **Requêtes par minute** qu’accepte le portail, pour qu’un afflux de demandes ne ralentisse pas l’application. Laissez vide pour la valeur par défaut. Choisissez **Enregistrer**.

### Types de demande et formulaires

![L’onglet Types de demande du portail Support informatique, avec Signaler un problème et Demander un accès](images/portal-settings.png)

Les types de demande sont ce que les demandeurs choisissent sur l’accueil du portail, dans l’ordre de l’onglet **Types de demande** (montez-les ou descendez-les). Chacun crée des tickets d’un type de ticket du projet, avec un formulaire construit à partir des champs du projet.

1. Choisissez **Ajouter**.
2. Saisissez le **Nom** et la **Description**, dans chaque langue, et choisissez une **Icône**.
3. Choisissez le **Type de ticket** : les demandes deviennent des tickets de ce type. Les types sous-tâche et jalon ne sont pas proposés.
4. Construisez le **Formulaire** : le résumé est **Toujours obligatoire** ; **Ajouter un champ** ajoute la description, la priorité, l’échéance ou un champ personnalisé du projet. Les champs exigés par la configuration du projet sont marqués **Exigé par la configuration** et restent. Activez **Obligatoire** sur les autres au besoin, et donnez à chaque champ un **Libellé sur le formulaire** et un **Texte d’aide** pour les demandeurs.
5. Choisissez **Enregistrer**.

Les champs qui montreraient des données internes (personnes, groupes, tickets) et les estimations de l’équipe ne sont jamais proposés sur un portail. Une liste alimentée par une [source externe](administration.md#sources) peut l’être : quiconque entre sur le portail peut alors rechercher toutes ses valeurs. N’y proposez donc pas une liste qui doit rester interne, comme celle de vos clients. Si la configuration du projet change ensuite, le formulaire suit ; un type de demande dont le type de ticket a disparu, ou qui exige un champ qu’un portail ne peut pas proposer, est masqué aux demandeurs et signalé dans la liste. **Retirer**, dans la fenêtre du type de demande, l’enlève du portail ; les tickets qu’il a créés restent.

Sous la liste, **Libellés des statuts pour les demandeurs** fixe le libellé que voient les demandeurs pour chaque statut du projet. Ils ne voient jamais les noms internes des statuts : sans libellé ici, ils voient celui défini dans la configuration du projet (voir [Administration](administration.md)), sinon « Reçue », « En cours » ou « Terminée ».

### Invitations

Dans l’onglet **Invitations**, **Inviter** envoie par e-mail un lien valable 7 jours. En l’acceptant, la personne obtient un compte pour ce portail ; sur un portail sur invitation, seuls les comptes invités entrent. Chaque invitation affiche son statut, et son menu propose **Renvoyer** et **Révoquer**. Un portail interne ne prend pas d’invitations : les membres internes y accèdent déjà.

### Apparence

Dans l’onglet **Apparence** :

- **Couleur de la marque** : choisissez une couleur proposée, ou **Autre** avec une couleur hexadécimale. Tout le thème du portail, clair et sombre, en découle, avec des contrastes accessibles.
- **Logo** : PNG, JPEG ou WebP, 2 Mo au plus. Il est analysé par l’antivirus, puis redimensionné pour l’en-tête du portail.
- **Texte d’accueil** : le titre de l’accueil du portail, en français et en anglais ; vide, c’est le nom du portail.

L’**Aperçu** montre le portail tel que le verront les demandeurs, en thème clair et en thème sombre. Choisissez **Enregistrer**.

### E-mails aux demandeurs

L’onglet **Emails** règle les trois e-mails que reçoivent les demandeurs au sujet de leurs demandes : **Demande reçue**, **Changement de statut** (de son statut public) et **Nouvelle réponse** (un commentaire public de l’équipe). Chacun utilise un modèle par défaut jusqu’à ce que vous écriviez le vôtre, en français et en anglais, en **Texte brut** ou en **Texte enrichi**, avec un **Objet**, un **Corps** et des **Variables** comme `{{key}}` ou `{{status}}`. Un bouton qui ouvre la demande et une ligne de conclusion sont toujours ajoutés. L’**Aperçu** montre l’e-mail avec des valeurs d’exemple ; **Utiliser le modèle par défaut** revient au modèle d’origine.

### Publier

Tant qu’il n’est pas publié, seuls les admins de l’organisation peuvent ouvrir le portail, avec un bandeau qui signale un aperçu. **Publier** l’ouvre aux demandeurs. **Dépublier** le referme : son adresse répond alors « introuvable ». Un portail ne peut être supprimé que dépublié ; ses tickets restent dans leur projet.

## Utiliser un portail en tant que demandeur

### L’accueil du portail

![L’accueil du portail Support informatique, avec ses deux types de demande : Signaler un problème et Demander un accès](images/portal-home.png)

L’accueil affiche le texte d’accueil et les types de demande sous **Choisissez un type de demande**. À côté, **Se connecter** si vous avez un compte, ou **Voir mes demandes** après connexion.

### Se connecter ou créer un compte

- Clients et fournisseurs se connectent avec leur adresse e-mail et leur mot de passe, ou avec **Recevoir un lien de connexion par e-mail** (le lien est valable 15 minutes). **Mot de passe oublié ?** envoie un lien pour en choisir un nouveau.
- Sur un portail ouvert à l’inscription, **Créer un compte** envoie un lien à votre adresse : ouvrez-le dans les 24 heures, puis choisissez votre nom et un mot de passe d’au moins 12 caractères.
- Si vous avez reçu une invitation, ouvrez le lien de l’invitation et choisissez **Accepter l’invitation**.
- Les membres de l’organisation choisissent **Se connecter avec le compte de l’organisation** et passent par leur connexion habituelle.

### Envoyer une demande

![Le formulaire du type de demande Signaler un problème](images/portal-request.png)

1. Sur l’accueil, choisissez un type de demande.
2. Remplissez le formulaire. Les champs marqués * sont obligatoires.
3. Avec un compte, vous pouvez ajouter des **Pièces jointes** avec **Choisir des fichiers**.
4. Choisissez **Envoyer la demande**.

Sans compte, sur un portail qui l’autorise, saisissez plutôt **Votre adresse e-mail**. Le portail vérifie automatiquement que vous n’êtes pas un robot, puis confirme **Demande … reçue** : un lien pour suivre la demande est envoyé à votre adresse. Gardez cet e-mail : le lien est votre seul moyen de revenir à la demande. Sans compte, on ne peut pas joindre de fichiers.

### Suivre vos demandes

![Mes demandes : la demande sur l’imprimante du deuxième étage qui n’imprime plus en couleur, avec son numéro, son statut et sa dernière mise à jour](images/portal-requests.png)

**Mes demandes** liste les demandes que vous avez envoyées sur ce portail, avec leur **Numéro**, leur **Résumé**, leur **Statut** et leur date de **Mise à jour**. Vous ne voyez jamais que vos propres demandes. **Nouvelle demande** revient aux types de demande.

Ouvrez une demande pour voir son statut, sa description, les **Échanges** avec l’équipe et ses **Pièces jointes**. Écrivez dans **Votre réponse** et choisissez **Envoyer** pour répondre ; vous pouvez joindre d’autres fichiers.

Sans compte, le lien de suivi ouvre la même page, en **Suivi de demande** : vous pouvez lire la demande et répondre, mais pas joindre de fichiers. Si vous créez plus tard un compte avec la même adresse et la confirmez, vos demandes précédentes lui sont rattachées.

Vous recevez un e-mail quand votre demande est reçue, quand son statut change et quand l’équipe répond.

## Traiter les demandes en équipe

Une demande est un ticket ordinaire du projet cible, du type de ticket du type de demande, avec le demandeur pour rapporteur. Vous le retrouvez dans le projet, la recherche et les boards comme tout autre ticket (voir [Tickets](tickets.md)).

Ce que voit le demandeur est limité :

- **Commentaires** : sous **Qui le voit**, un nouveau commentaire est **Interne** par défaut, jamais montré sur le portail. Choisissez **Public (portail)** pour répondre au demandeur : le commentaire apparaît sur le portail et le demandeur reçoit l’e-mail **Nouvelle réponse**.
- **Pièces jointes** : les fichiers ajoutés dans l’application sont internes. **Montrer … sur le portail** en rend un public ; **Masquer … du portail** le retire. Les fichiers du demandeur sont publics.
- **Statut** : le demandeur voit son libellé public, jamais le nom interne du statut.
