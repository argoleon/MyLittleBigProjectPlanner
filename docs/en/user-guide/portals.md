# Request portals

A request portal gives customers, suppliers or colleagues a simple site where they submit requests and follow them, without access to the application itself. Each request becomes a ticket of a project. The first part of this page is for the organization admins who set portals up; the second, for the requesters who use them; the last, for the team that handles the requests.

En français : [Portails de demandes](../../fr/user-guide/portals.md)

## Set up a portal

Portals are managed by organization admins, under **Portals** in the navigation. The list shows each portal's **Target project**, **Access** and **State** (**Draft** or **Published**).

### Create a portal

1. Select **New portal**.
2. Enter its **Name**, its **Address** (2 to 40 lower-case letters, digits and single hyphens, such as `it-help-desk`) and its **Target project**, whose tickets the requests become.
3. Select **Create**.

The portal starts as a draft, internal, without requests from people without an account. It is reached at `/portal/<address>` on your organization's site, for example `/portal/it-help-desk`.

Its settings page has five tabs, and at the top **Preview the portal** (or **View the portal** once published), **Publish**, **Unpublish** and **Delete**.

### Choose who can access it

On the **General** tab, under **Who can access the portal?**:

| Access | Who reaches the portal |
| --- | --- |
| **Public** | Everyone, including people without an account if you allow requests without an account |
| **Authenticated** | Any account of the organization, internal or external |
| **Internal** | The organization's internal members, signed in with their usual account |
| **Invitation only** | Only the accounts invited to this portal |

Two options complete the access:

- **Allow requests without an account** (public portals only): requesters give their email, an anti-bot check runs automatically, and they receive a signed tracking link.
- **Open sign-up for external accounts** (public and authenticated portals only): customers and suppliers create their own account. Otherwise, they need an invitation.

The same tab changes the name and address (the address is fixed while the portal is published), the target project (fixed once the portal has request types), and the **Request limit**: the **Requests per minute** the portal accepts, so that a peak of requests does not slow down the application. Leave it empty for the default. Select **Save**.

### Request types and their forms

![The Request types tab of the IT help desk portal, with Report a problem and Request access](images/portal-settings.png)

Request types are what requesters choose from on the portal's home, in the order of the **Request types** tab (move them up and down). Each one creates tickets of one ticket type of the project, with a form built from the project's fields.

1. Select **Add**.
2. Enter the **Name** and **Description**, in each language, and choose an **Icon**.
3. Choose the **Ticket type**: requests become tickets of this type. Sub-task and milestone types are not offered.
4. Build the **Form**: the summary is **Always required**; **Add a field** adds the description, the priority, the due date or a custom field of the project. Fields the project configuration requires are **Required by the configuration** and stay. Set **Required** on the others as needed, and give any field a **Label on the form** and a **Help text** for requesters.
5. Select **Save**.

Fields that would show internal data (people, groups, tickets) and the team's estimates are never offered on a portal. A list fed by an [external source](administration.md#sources) can be: whoever enters the portal can then search all its values, so do not offer one that should stay internal, such as your customers. If the project configuration changes later, the form follows it; a request type whose ticket type is gone, or which needs a field a portal cannot offer, is hidden from requesters and flagged in the list. **Remove**, in the request type's dialog, takes it off the portal; the tickets it created stay.

Below the list, **Status labels shown to requesters** sets the label requesters see for each status of the project. Requesters never see internal status names: without a label here, they see the one set in the project configuration (see [Administration](administration.md)), else "Open", "In progress" or "Done".

### Invitations

On the **Invitations** tab, **Invite** sends a link by email, valid for 7 days. Accepting it gives the person an account for this portal; on an invitation-only portal, only invited accounts get in. Each invitation shows its status, and its menu offers **Send again** and **Revoke**. An internal portal takes no invitations: internal members already reach it.

### Appearance

On the **Appearance** tab:

- **Brand color**: choose a preset or **Other** with a hexadecimal color. The whole theme of the portal, light and dark, derives from it with accessible contrasts.
- **Logo**: PNG, JPEG or WebP, 2 MB at most. It is scanned by the antivirus, then resized for the portal's header.
- **Welcome text**: the headline of the portal's home, in French and in English; left empty, the portal's name.

The **Preview** shows the portal as requesters will see it, in the light and the dark theme. Select **Save**.

### Emails to requesters

The **Emails** tab sets the three emails requesters receive about their requests: **Request received**, **Status changed** (its public status) and **New reply** (a public comment from the team). Each uses a default template until you write your own, in French and in English, as **Plain text** or **Rich text**, with a **Subject**, a **Body** and **Variables** such as `{{key}}` or `{{status}}`. A button opening the request and a closing line are always added. The **Preview** shows the email with sample values; **Use the default template** goes back to the default.

### Publish

Until it is published, only organization admins can open the portal, with a banner saying it is a preview. **Publish** opens it to requesters. **Unpublish** closes it again: its address then answers "not found". A portal can only be deleted while unpublished; its tickets stay in their project.

## Use a portal as a requester

### The portal's home

![The home of the IT help desk portal, with its two request types: Report a problem and Request access](images/portal-home.png)

The home shows the welcome text and the request types under **Choose a request type**. Beside them, **Sign in** if you have an account, or **See my requests** once you are signed in.

### Sign in or create an account

- Customers and suppliers sign in with their email and password, or with **Email me a sign-in link** (the link works for 15 minutes). **Forgot your password?** sends a link to choose a new one.
- On a portal open to sign-up, **Create an account** sends a link to your email: open it within 24 hours, then choose your name and a password of at least 12 characters.
- If you were invited, open the link of the invitation and select **Accept the invitation**.
- Members of the organization select **Sign in with your organization account** and use their usual sign-in.

### Submit a request

![The form of the Report a problem request type](images/portal-request.png)

1. On the home, choose a request type.
2. Fill in the form. Fields marked * are required.
3. With an account, you can add **Attachments** with **Choose files**.
4. Select **Send the request**.

Without an account, on a portal that allows it, enter **Your email address** instead. The portal checks automatically that you are not a robot, then confirms **Request … received**: a link to follow the request is sent to your email. Keep that email, as the link is your only way back to the request. Files cannot be attached without an account.

### Follow your requests

![My requests: the request about the printer that does not print in color, with its number, status and last update](images/portal-requests.png)

**My requests** lists the requests you submitted on this portal, with their **Number**, **Summary**, **Status** and when they were **Updated**. You only ever see your own requests. **New request** goes back to the request types.

Open a request to see its status, its description, the **Conversation** with the team and its **Attachments**. Write in **Your reply** and select **Send** to answer; you can attach more files.

Without an account, the tracking link opens the same page, as **Request tracking**: you can read the request and reply, but not attach files. If you later create an account with the same email and confirm it, your earlier requests are attached to it.

You receive an email when your request is received, when its status changes and when the team replies.

## Handle requests as a team

A request is an ordinary ticket of the target project, of the request type's ticket type, with the requester as its reporter. You find it in the project, the search and the boards like any other ticket (see [Tickets](tickets.md)).

What the requester sees is limited:

- **Comments**: under **Who sees it**, a new comment is **Internal** by default, never shown on the portal. Choose **Public (portal)** to answer the requester: they see it on the portal and receive the **New reply** email.
- **Attachments**: files added in the application are internal. **Show … on the portal** makes one public; **Hide … from the portal** takes it back. The requester's own files are public.
- **Status**: the requester sees its public label, never the internal status name.
