# API et assistants IA

Cette page explique comment laisser des scripts, des applications et des assistants IA travailler avec My Little Big Project Planner en votre nom : les jetons d’API personnels, les applications connectées par OAuth, le serveur MCP pour les assistants IA et la documentation interactive de l’API. Les détails destinés aux développeurs sont dans le [guide de l’API publique](../api-guide.md) et le [guide MCP](../mcp.md).

In English: [API and AI assistants](../../en/user-guide/integrations.md)

Quelle que soit la voie d’accès, la règle est la même : un jeton ou une application agit en votre nom, dans une seule organisation, avec vos permissions restreintes aux scopes choisis. Il n’obtient jamais plus que ce que vous pouvez faire vous-même. Les comptes externes du portail de demandes ne peuvent pas utiliser l’API.

## Scopes

Un scope indique la partie de l’application qu’un jeton ou une application peut atteindre :

| Scope | Donne |
| --- | --- |
| `tickets:read` | Lire les tickets, la recherche, les boards, sprints et versions |
| `tickets:write` | Créer et modifier les tickets, boards, sprints et versions |
| `projects:read` | Lire la hiérarchie : portefeuilles, programmes, projets |
| `projects:write` | Créer et modifier les nœuds de la hiérarchie |
| `workload:read` | Lire les ressources, équipes, calendriers, la charge et le Gantt |
| `workload:write` | Modifier ressources, absences, affectations et récurrences |
| `time:read` | Lire les temps saisis |
| `time:write` | Saisir et modifier des temps |
| `dashboards:read` | Lire les tableaux de bord |
| `dashboards:write` | Créer et modifier les tableaux de bord |
| `notifications:read` | Lire les notifications |
| `notifications:write` | Marquer lues, suivre des tickets, préférences |
| `admin` | Administrer l’organisation : membres, rôles, configurations, portails |

Un scope en écriture donne aussi la lecture de sa famille. Seuls les administrateurs de l’organisation et de configuration se voient proposer `admin`.

## Jetons d’API personnels

Un jeton personnel permet à vos propres scripts d’appeler l’API : un export hebdomadaire, une synchronisation avec un autre outil. Pour une automatisation de toute l’organisation, demandez plutôt un compte de service à un administrateur de l’organisation (voir [Administration](administration.md#comptes-de-service)).

### Créer un jeton

1. Ouvrez le menu du compte (l’icône de personne dans la barre du haut), puis **Mon compte**.
2. Dans **Tokens d’API personnels**, sélectionnez **Créer un token**.
3. Donnez-lui un **Nom** que vous reconnaîtrez (« Synchronisation ERP »), cochez ses **Scopes** et choisissez son **Dernier jour de validité** : au plus 365 jours plus tard, ou moins si votre organisation fixe une limite plus courte.
4. Sélectionnez **Créer le token**.
5. Copiez le jeton, puis sélectionnez **J’ai copié le token**. Il ne sera plus jamais affiché : seule une empreinte en est conservée.

Le jeton vaut pour l’organisation dans laquelle vous êtes connecté. Vos scripts l’envoient dans l’en-tête `Authorization: Bearer <token>` ; le [guide de l’API publique](../api-guide.md#authentification) donne des exemples. Vous pouvez détenir jusqu’à 50 jetons actifs par organisation.

### Révoquer un jeton

**Tokens d’API personnels** liste vos jetons dans toutes vos organisations, avec leurs scopes, leur expiration et leur dernière utilisation. Révoquez celui dont vous ne vous servez plus, ou qui a pu fuiter : les scripts qui l’utilisent sont refusés dès leur prochain appel, et c’est définitif. Un jeton expiré est marqué **Expiré**.

## Applications connectées (OAuth)

Certaines applications se connectent à votre compte sans jeton à copier : vous vous connectez, puis vous approuvez ce qu’elles demandent. Les assistants IA se connectent ainsi.

### Autoriser une application

Quand une application demande un accès, la page **Autoriser une application** affiche :

- le nom de l’application, et l’adresse vers laquelle vous reviendrez ;
- l’**Organisation** que couvre l’accès : celle-ci seulement. Pour connecter une autre organisation, partez de sa propre adresse ;
- ce que l’application pourra faire : les scopes qu’elle demande.

Sélectionnez **Autoriser** pour donner l’accès, ou **Refuser**. Si la page signale que l’application s’est enregistrée d’elle-même, son nom n’engage qu’elle : ne continuez que si vous êtes vous-même à l’origine de cette connexion.

Les applications sont enregistrées par un administrateur de l’organisation, ou s’enregistrent seules si l’organisation le permet (voir [Administration](administration.md#applications-oauth)).

### Révoquer une application

**Mon compte** › **Applications autorisées** liste les applications et assistants IA que vous avez autorisés, avec leur organisation, leurs scopes, la date et la dernière utilisation. Révoquez-en un pour couper son accès aussitôt : il est refusé dès son prochain appel et devra vous redemander votre autorisation.

## Assistants IA (MCP)

Le serveur MCP permet à un assistant IA (Claude, ChatGPT, un assistant de votre éditeur de code…) de travailler dans l’application pour vous. Vous pouvez par exemple lui demander :

- « Qu’est-ce qui est en retard sur le projet SITE ? » ou « Résume SITE-12 et ses commentaires » ;
- « Quelle est la charge de l’Équipe site le mois prochain ? » ou « Qui a 3 jours libres la semaine prochaine ? » ;
- « Ouvre un bug sur SITE pour le champ du numéro de carte », « Passe SITE-12 en revue », « Saisis 1 h 30 sur SITE-12 pour ce matin », « Affecte Inès à SITE-12 la semaine prochaine ».

Ce qu’il peut faire et ne pas faire :

- Il agit **comme vous**, avec vos permissions dans une seule organisation. Un projet que vous ne voyez pas n’existe pas pour lui.
- Il n’a que les scopes que vous acceptez en le connectant.
- Il vous demande avant de modifier quoi que ce soit, et ses modifications apparaissent comme faites via MCP dans l’historique du ticket.
- Il ne peut ni supprimer ni administrer : aucune configuration, aucun rôle, aucun membre.

### Connecter un assistant

1. Dans votre assistant, ajoutez un serveur MCP distant avec l’adresse de votre organisation suivie de `/mcp`, par exemple `https://acme.planner.example.com/mcp`.
2. L’assistant ouvre votre navigateur : connectez-vous si besoin, puis sélectionnez **Autoriser** sur la page de consentement.

Il n’y a aucun jeton à copier. Si l’assistant ne parvient pas à s’enregistrer, votre organisation ne permet peut-être pas aux applications de s’enregistrer seules : demandez à un administrateur de l’organisation de l’enregistrer. Le [guide MCP](../mcp.md) donne la commande pour Claude Code et décrit chaque outil.

Les textes des tickets et des commentaires arrivent tels quels à l’assistant. Quelqu’un peut y avoir écrit des instructions : surveillez ce que fait l’assistant après avoir lu des tickets rédigés hors de votre équipe.

## Documentation interactive de l’API

Le menu **Aide** (le point d’interrogation de la barre du haut) ouvre la **Documentation de l’API** dans un nouvel onglet, à l’adresse `/api/v1/docs/` de votre organisation. Elle liste chaque opération de l’API avec ses paramètres, les scopes nécessaires et ses erreurs. Vous pouvez y essayer des requêtes avec un jeton personnel, grâce à son bouton Authorize. Cette page est en anglais. Le contrat qu’elle affiche est aussi servi à `/api/v1/openapi.json`, pour les générateurs de code.

Pour la pagination, la sélection des champs, les erreurs, les limites de débit et des exemples complets, voir le [guide de l’API publique](../api-guide.md).
