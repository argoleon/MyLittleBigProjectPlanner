# Membres et connexion

[Guide d’exploitation](README.md) › Membres et connexion

## Sessions

Les membres se connectent avec leur email et leur mot de passe (empreintes Argon2id), ou par le fournisseur d’identité de leur organisation. Les sessions sont dans Valkey : n’importe quelle instance de l’`api` les sert, et elles survivent à un redémarrage.

- Une session se termine après `SESSION_IDLE_MINUTES` sans activité (8 heures par défaut), et au plus tard `SESSION_MAX_AGE_HOURS` après la connexion (3 jours). Se déconnecter ou réinitialiser son mot de passe la termine aussitôt.
- Son cookie est `HttpOnly`, `Secure` et `SameSite=Lax`, limité au nom d’hôte de l’organisation.
- Après 5 échecs de connexion sur un email, ou 30 depuis une même adresse, la connexion est refusée pendant 15 minutes. Un compte n’est jamais bloqué plus longtemps : quiconque connaît un email pourrait alors en priver son titulaire. La vérification en deux étapes ou le SSO protège mieux un compte.
- Les mots de passe ont au moins 12 caractères, et les plus courants (`Password2026!`, un motif répété, une suite du clavier) sont refusés.
- Réinitialiser un mot de passe oublié révoque aussi les jetons d’API du compte et les applications qu’il a autorisées, dans toutes ses organisations. Le changer depuis Mon compte le fait sur demande.

Dans Mon compte, les membres choisissent leur langue et leur fuseau horaire (celui de l’organisation s’applique tant qu’ils n’en choisissent pas), changent leur mot de passe (ce qui termine leurs autres sessions, dans toutes leurs organisations) et voient leurs sessions ouvertes avec l’appareil et la dernière activité, et peuvent terminer chacune d’elles.

## Vérification en deux étapes

Les membres peuvent activer la vérification en deux étapes avec une application d’authentification (TOTP), avec 8 codes de secours à usage unique. Un administrateur de l’organisation peut l’exiger pour chaque membre qui se connecte par mot de passe (Administration › Authentification) ; les membres qui ne l’ont pas l’activent alors à leur connexion suivante. Après 5 codes faux, la vérification du compte est bloquée 15 minutes. Les portails de demandes demandent aussi le code, quand un compte protégé ainsi s’y connecte par mot de passe.

Les codes de secours ont 20 caractères depuis la v0.18.0. Les codes plus courts donnés auparavant restent valables : pour en obtenir de nouveaux, désactivez la vérification en deux étapes, puis réactivez-la.

Les secrets TOTP sont chiffrés avec `data_encryption_key` : gardez une copie de cette clé avec les sauvegardes.

## Fournisseurs d’identité (OIDC)

Les administrateurs de l’organisation ajoutent des fournisseurs d’identité OIDC (Entra ID, Google, Okta, Keycloak…) dans Administration › Authentification : URL de l’émetteur, identifiant et secret du client (stocké chiffré avec `data_encryption_key`). Déclarez chez le fournisseur l’URI de redirection affichée : `https://<hôte de l’organisation>/api/v1/auth/oidc/callback`.

- Les membres sont reconnus par leur email, que le fournisseur doit garantir (`email_verified`), ou par un attribut de l’annuaire choisi par l’administrateur (`upn`…). Personne n’est créé à la volée : les membres sont d’abord invités.
- La politique peut ensuite exiger le SSO pour les membres internes. Les membres marqués comme comptes locaux gardent leur mot de passe : les prestataires hors de l’annuaire, et l’administrateur créé à l’installation, pour qu’un SSO en panne ne bloque personne.
- Les émetteurs doivent être en HTTPS (`OIDC_ALLOW_HTTP=true` est réservé au développement).
- Les émetteurs d’un réseau privé sont acceptés avec une seule organisation, et refusés avec plusieurs (`TENANCY_MODE=multi`) sauf avec `OIDC_ALLOW_PRIVATE_ADDRESSES=true`. Quand un test échoue, la raison est dans les journaux de l’`api`.

**SAML et LDAP / Active Directory** passent par Keycloak (profil `sso`) : configurez le fournisseur d’identité SAML ou la fédération d’utilisateurs LDAP dans Keycloak (`https://<MLBPP_DOMAIN>/auth`, utilisateur `admin`, mot de passe dans `deploy/secrets/keycloak_admin_password`), puis ajoutez Keycloak à l’organisation comme fournisseur OIDC, avec l’émetteur `https://<MLBPP_DOMAIN>/auth/realms/<realm>`.

## Membres, invitations et groupes

Les administrateurs de l’organisation gèrent les membres dans Administration › Membres.

- **Inviter** : un email est invité comme membre interne (l’application) ou externe (le portail de demandes seulement), avec un rôle. Le worker envoie par email un lien valable 7 jours, qui peut être renvoyé ou révoqué.
- **Accepter** : ouvrir le lien crée le compte avec le nom et le mot de passe choisis, ou ajoute l’organisation à un compte existant, dont le mot de passe ne change pas et qui se connecte ensuite comme d’habitude.
- **Modifier ou retirer** : un changement de rôle s’applique à la requête suivante du membre. Retirer un membre, ou le rendre externe, termine aussitôt ses sessions dans cette organisation ; son compte et ses autres organisations restent. Le dernier administrateur actif ne peut être ni rétrogradé ni retiré.
- Les **groupes** rassemblent des membres, pour leur donner des rôles ensemble.
- Ces changements sont journalisés avec la cible de journal `audit`.

## Plusieurs organisations

Un compte peut appartenir à plusieurs organisations ; une session en tient une. En mode multi-organisation, le sélecteur d’organisation du tiroir de navigation liste les organisations du membre avec son rôle dans chacune. En choisir une y ouvre une session par un lien à usage unique valable 60 secondes, sous la politique de cette organisation (SSO, vérification en deux étapes). Les membres externes (portail de demandes) ne se voient pas proposer l’application interne.

## Super administrateur de la plateforme

Le super administrateur de la plateforme (le premier administrateur, `BOOTSTRAP_ADMIN_EMAIL`) dispose d’une entrée **Plateforme** dans le menu, que les autres ne voient pas :

- **Organisations** : rechercher, créer, inviter le premier administrateur d’une nouvelle organisation, modifier (langue, fuseau horaire, quotas, capacité par défaut), [exporter](organization-export.md) et supprimer les organisations (voir [Installation](installation.md#5-première-organisation-et-administrateur)).
- **Comptes** : retrouver un compte par son e-mail et l’effacer (voir [Protection des données](data-protection.md)).

Connectez-vous avec votre mot de passe : une connexion par le fournisseur d’identité d’une organisation n’ouvre pas la plateforme. L’API offre la même chose sous `/api/v1/platform`.
