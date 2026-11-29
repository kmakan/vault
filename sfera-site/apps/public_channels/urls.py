from django.urls import path

from . import views

app_name = "public_channels"

urlpatterns = [
    path("", views.PublicChannelListView.as_view(), name="list"),
    path("media/<str:blob_id>/", views.PublicMediaView.as_view(), name="media"),
    path("comments/<str:channel_id>/<str:post_id>/", views.PublicCommentsView.as_view(), name="comments"),
    path("<str:channel_id>/", views.PublicChannelView.as_view(), name="detail"),
]
