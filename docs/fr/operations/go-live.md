# Mise en production

[Guide d’exploitation](README.md) › Mise en production

Comment une version passe de sa branche de version à la production : la campagne de recette sur des versions candidates, la liste de contrôle du go/no-go, la mise en production, et le retour en arrière si elle se passe mal. La première mise en production du MVP, v0.17.0, la suit, et les suivantes aussi.

## Le chemin d’une version

1. **Branche de version.** `release/X.Y.Z` est créée depuis `develop` une fois le lot terminé : numéros de version, journal des modifications, notes de mise à jour. Seules des corrections y entrent ensuite.
2. **Version candidate.** Étiqueter la branche `vX.Y.Z-rc.1`. Le workflow de publication publie ses images et ses SBOM (voir [Environnements](environments.md#versions-et-versions-candidates)).
3. **Environnement de recette.** `just deploy acceptance vX.Y.Z-rc.1`, qui vérifie l’environnement une fois déployé.
4. **Tour de recette.** `just acceptance-round vX.Y.Z-rc.1` ouvre le ticket de suivi du tour. Les utilisateurs clés déroulent les scénarios du [catalogue de recette](../acceptance/README.md) et signalent les anomalies.
5. **Corrections.** Chaque anomalie bloquante est corrigée par une pull request vers la branche de version, avec un test qui la reproduit. Puis la candidate suivante (`rc.2`) est étiquetée et déployée, et un nouveau tour est ouvert. Ses scénarios réussis au tour précédent restent cochés, sauf ceux que touchent les corrections : `just acceptance-round vX.Y.Z-rc.2 <ticket précédent> L05 L08-US03`.
6. **Répétition du retour en arrière**, en recette, avec une candidate déployée par-dessus la précédente ([Environnements](environments.md#répétition)). Sa durée entre dans la liste de contrôle.
7. **Réunion de go/no-go**, sur la liste de contrôle ci-dessous.
8. **Publication.** Sur un go :
   - Fusionner la branche de version dans `main` par une pull request.
   - Une fois la CI de `main` au vert, étiqueter `vX.Y.Z` sur le commit de fusion. Le workflow de publication publie les images, et `latest`.
   - Publier la version GitHub, avec le journal des modifications de la version et les SBOM.
   - Refusionner `main` dans `develop`.
9. **Production.**
   - `just deploy production vX.Y.Z`, puis le test de fumée : un utilisateur clé se connecte, ouvre un projet et crée un ticket.
   - Annoncer la version aux utilisateurs, avec le [guide utilisateur](../user-guide/README.md) et l’endroit où signaler un problème.

## Liste de contrôle du go/no-go

La copier dans un ticket intitulé « Go/no-go : vX.Y.Z » avant la réunion. Remplir chaque ligne avec sa preuve (un lien) ; chaque participant donne son accord dans un commentaire. Le go demande chaque ligne cochée, ou une exception écrite dans le ticket et acceptée par le product owner.

```markdown
**Candidate :** vX.Y.Z-rc.N (commit …) · **Réunion :** AAAA-MM-JJ

Recette
- [ ] Chaque scénario essentiel est réussi ou a un contournement accepté : ticket du tour #…
- [ ] Scénarios importants : échecs listés, chacun avec sa décision
- [ ] Aucune anomalie ouverte étiquetée `acceptance` qui bloque un scénario essentiel
- [ ] Chaque correction de candidate a son test, et la CI de la branche de version est au vert à vX.Y.Z-rc.N

Objectifs (spécification §19)
- [ ] Test de charge sur la candidate : lectures < 200 ms et écritures < 500 ms au 95e centile, 1 000 utilisateurs (`just load-test`, rapport dans docs/en/developer-guide/load-tests.md)
- [ ] Chargement initial < 2 s, heatmap 200 ressources × 3 mois < 1 s, Gantt 5 000 lignes (CI : `just web-bench`, test de chargement initial sur la stack)
- [ ] Exercice de restauration : perte < 15 min, service rétabli < 4 h (docs/en/developer-guide/restore-drill.md)

Sécurité et qualité
- [ ] Audit de sécurité : aucun constat élevé ou critique ouvert (docs/en/developer-guide/security-audit.md) ; DAST de la CI de la candidate sans nouvelle alerte
- [ ] Suite d’isolation des organisations au vert (CI)
- [ ] Dépendances : `cargo-deny` et `just web-audit` au vert, aucune exception échue
- [ ] Accessibilité : audit et déclaration à jour (docs/fr/accessibility-audit.md), passage au lecteur d’écran fait

Exploitation
- [ ] Machine de production : installée selon le guide d’exploitation, DNS et certificat valides, `just env-check production` au vert sur sa version actuelle (ou sur la stack avant la première version)
- [ ] Les emails de la production arrivent dans une vraie boîte (une invitation envoyée et reçue)
- [ ] Sauvegardes de la production : première sauvegarde complète faite ; `pgbackrest_cipher_pass` et `data_encryption_key` gardés hors de la machine
- [ ] Alertes : profil `observability` en production, une alerte de test reçue par email
- [ ] Retour en arrière répété en recette : … minutes (`just rollback acceptance`)
- [ ] Première mise en production seulement : le repli est convenu (plus bas)

Documentation et support
- [ ] Notes de version (CHANGELOG.md) avec les notes de mise à jour
- [ ] Captures du guide utilisateur reprises sur la branche de version (`just docs-screenshots`)
- [ ] Utilisateurs informés : date, interruption, où signaler un problème

Accords : product owner, responsable de la mise en production, exploitant, représentant des utilisateurs clés.
```

## Revenir en arrière en production

Décider de revenir en arrière quand une anomalie bloquante n’a ni correction ni contournement dans la journée, ou que des données sont fausses après la mise en production. La décision revient au product owner, avec le responsable de la mise en production.

- **Après une mise à jour** (la version précédente tournait en production) : `just rollback production`. Il redéploie la version précédente, et restaure la base et les fichiers au point de restauration noté avant la mise à jour ([Environnements](environments.md#revenir-en-arrière)). Ce que les utilisateurs ont saisi depuis est perdu : leur dire quoi saisir à nouveau. Puis corriger l’anomalie sur une branche de correctif (`hotfix/X.Y.Z`), et la publier par le même chemin.
- **Première mise en production** (aucune version précédente) : rien à restaurer. Revenir en arrière, c’est retourner aux outils d’avant.
  1. Convenir avant la mise en production de ce que cela veut dire : quel outil, et qui ressaisit quoi.
  2. Exporter ce que les utilisateurs ont saisi : listes en CSV ou Excel ([Recherche et filtres](../user-guide/search.md#exporter-une-liste)), et les exports de données personnelles pour qui les demande.
  3. Arrêter la stack : `docker compose -f deploy/compose.yaml down`. Les volumes et les sauvegardes restent, pour une prochaine tentative.
